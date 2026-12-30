"""No model or private fixture is needed for these route contract tests."""

import unittest
from paired_routes import route
from paired_routes_report import ARMS, effects, summarize, verify


def make_cases():
    arms = {}
    for i, key in enumerate(ARMS, 1):
        provider = dict(live="live", memo="cache").get(key, "fixed")
        arms[key] = [
            dict(
                case=0,
                arm=key,
                order=1,
                position=i if key != "memo" else 1,
                rank=1,
                docs=1,
                results="p00001.md",
                wire_tokens=16,
                router_ms=1,
                encoded=0,
                reused=0,
                followups=0,
                ms=3,
                lookup_ms=3,
                follow_ms=0,
                mode="bm25",
                source=provider,
                proposed="bm25" if provider != "fixed" else "",
                depth="single",
                route_score="0.98",
                response="a" * 64,
            )
        ]
    return arms


class RouteAudit(unittest.TestCase):
    def test_totals(self):
        by = verify(make_cases(), 1)
        row = summarize("live", by["live"])
        self.assertEqual(
            (row["hit3"], row["bm25"], row["p95_ms"], row["judge_calls"]), (1, 1, 3, 1)
        )
        memo = summarize("memo", by["memo"])
        self.assertEqual((memo["judge_calls"], memo["cache_hits"]), (0, 1))
        c = effects(by["live"], by["memo"], [{"article": 0}], 10)
        self.assertEqual((c["upper"], c["lower"], c["same_response"]), (0, 0, 1))

    def test_missing_or_changed_route(self):
        for arm, key, val in [
            ("live", "rank", 3),
            ("memo", "source", "live"),
            ("memo", "response", "b" * 64),
            ("live", "depth", "not-a-depth"),
            ("memo", "mode", "semantic"),
            ("semantic", "results", "p001.md p002.md"),
            ("bm25", "position", 2),
            ("memo", "route_score", "nan"),
            ("memo", "lookup_ms", "nan"),
            ("memo", "follow_ms", -3),
            ("live", "encoded", -1),
            ("adaptive", "response", "0"),
        ]:
            data = make_cases()
            data[arm][0][key] = val
            with self.subTest(arm=arm, key=key), self.assertRaises(ValueError):
                verify(data, 1)
        data = make_cases()
        data["hybrid"] = []
        with self.assertRaises(ValueError):
            verify(data, 1)

    def test_distinguish_proposal_from_effective_route(self):
        diagnostic = """route=Search
{"provider":"jev","source":"live","mode":"adaptive","elapsed_ms":27,"answer":{"route":"hybrid","probability":0.5,"depth":"single"}}
adaptive mode=Semantic
gemma encoded=1 reused=964"""
        r = route(diagnostic, "live")
        self.assertEqual(
            (r["mode"], r["proposed"], r["router_ms"], r["encoded"]),
            ("semantic", "hybrid", 27, 1),
        )
        with self.assertRaises(ValueError):
            route(diagnostic, "memo")
        with self.assertRaises(ValueError):
            route("Embedding unavailable, using BM25", "adaptive")
        with self.assertRaises(ValueError):
            route("route=Search", "live")

    def test_cache_boundaries(self):
        from paired_route_blocks import check, summary as window_summary

        a = make_cases()
        fresh = dict(a["live"][0], mode="hybrid", encoded=1)
        warm = dict(fresh, source="cache", encoded=0, first=1, launch_ms=0.25)
        check(warm, fresh, True)
        check(dict(warm, encoded=1), fresh, False)
        for key, val in [
            ("encoded", 1),
            ("source", "live"),
            ("mode", "semantic"),
            ("response", "0" * 64),
            ("wire_tokens", 17),
        ]:
            with self.subTest(k=key), self.assertRaises(ValueError):
                check(dict(warm, **{key: val}), fresh, True)
        report = window_summary([warm], "repeat")
        self.assertEqual(
            (report["request_s"], report["with_launch_s"], report["cached_decisions"]),
            (0.003, 0.00325, 1),
        )

    def test_response_accounting(self):
        from paired_routes_answers import split
        from unittest.mock import patch

        value = dict(
            case=0,
            article=0,
            em=1,
            input=10,
            cache_read=4,
            cache_write=0,
            output=2,
            total=16,
            seconds=1.3,
        )
        unique = {"x": value, "y": dict(value, case=1)}
        with patch("paired_routes_answers.verify", return_value=({}, {"x": value})):
            r = split(unique, "archive")
            self.assertEqual(
                [(a["method"], a["n"], a["total"]) for a in r],
                [("reused", 1, 16), ("new", 1, 16)],
            )
            with self.assertRaises(ValueError):
                split(dict(unique, x=dict(value, seconds=0.7)), "archive")
        self.assertEqual(split(unique, None)[0]["total"], 32)

    def test_answer_evidence(self):
        from paired_routes_answers import paired_inputs
        from unittest.mock import patch
        from pathlib import Path

        k = "c" * 64
        answers = {
            name: {
                0: dict(
                    digest=k,
                    case=0,
                    article=1,
                    rank=1,
                    ms=3.5,
                    model="deepseek-v4.1-flash-eco",
                )
            }
            for name in ARMS
        }
        inputs = ({k: (0, dict(article=1), [])}, [(0, n, k, 1, 3.5) for n in ARMS])
        p = Path(".")
        with (
            patch("paired_routes_answers.load", return_value=inputs),
            patch("paired_routes_answers.verify", return_value=(answers, {k: dict()})),
        ):
            paired_inputs(p, p, p, p, "model")
            for field, val in [
                ("article", 2),
                ("rank", 3),
                ("ms", 0.4),
                ("digest", "f" * 64),
                ("model", "different"),
            ]:
                with (
                    self.subTest(field=field),
                    self.assertRaises(ValueError),
                    patch.dict(answers["memo"][0], {field: val}),
                ):
                    paired_inputs(p, p, p, p, "model")

    def test_threshold_replay(self):
        from paired_route_thresholds import replay

        by = verify(make_cases(), 1)
        arms = {
            name: {0: dict(digest="d", em=1, total=320, char_f1=1)} for name in ARMS
        }
        self.assertEqual(replay(by, arms, 0.75)["accepted"], 1)
        self.assertEqual(replay(by, arms, 1.0)["defaulted"], 1)
        by["live"][0]["rank"] = 0
        with self.assertRaises(ValueError):
            replay(by, arms, 0.75)

    def test_routing_charge_is_separate(self):
        from decimal import Decimal
        from paired_routes_answers import account

        row = dict(
            method="live", input=1_000_000, cache_read=0, cache_write=0, output=0
        )
        rates = [Decimal("0.03")] * 4
        self.assertEqual(account(row, rates, None)["combined_est_usd"], "")
        self.assertEqual(account(row, None, Decimal("0.05"))["combined_est_usd"], "")
        self.assertEqual(
            account(row, rates, Decimal("0.05"))["combined_est_usd"], "0.0800000000"
        )
        row["method"] = "memo"
        self.assertEqual(
            account(row, rates, Decimal("0.05"))["combined_est_usd"], "0.0300000000"
        )
        with self.assertRaises(ValueError):
            account(row, rates, Decimal("-0.1"))

    def test_overlap_checks_order_responses_and_unused_query_vectors(self):
        from paired_overlap import observe
        from paired_overlap_report import audit, audit_replay, summarize

        fixed = verify(make_cases(), 1)
        answers = {"bm25": {0: dict(em=1, total=30, article=7)}}
        control = fixed["live"][0] | dict(
            arm="serial", position=1, query_ms=0, overlap="none"
        )
        other = control | dict(arm="overlap", position=2)
        out = audit([control, other], fixed, answers, 1)
        replay = [{k: str(v) for k, v in control.items()}]
        self.assertEqual(audit_replay(out["serial"], replay)["replay_matches"], 1)
        with self.assertRaises(ValueError):
            audit_replay(out["serial"], [replay[0] | dict(response="b" * 64)])
        self.assertEqual([r["em"] for r in summarize(out)], [1, 1])
        for bad in (
            dict(position=1),
            dict(overlap="used"),
            dict(response="b" * 64),
            dict(ms=0),
            dict(source="cache"),
            dict(encoded=1),
            dict(query_ms=1),
        ):
            with self.subTest(change=bad), self.assertRaises(ValueError):
                audit([control, other | bad], fixed, answers, 1)
        with self.assertRaises(ValueError):
            audit([control], fixed, answers, 1)
        msg = "gemma overlap=discarded query_ms=481"
        self.assertEqual(observe(msg), dict(overlap="discarded", query_ms=481))
        with self.assertRaises(ValueError):
            observe(msg + "\n" + msg)


if __name__ == "__main__":
    unittest.main()
