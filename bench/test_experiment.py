"""Offline checks for the bounded-cache, budget and answer repeats protocol."""

import csv
import hashlib
import json
import sqlite3
import tempfile
import unittest
from contextlib import closing
from decimal import Decimal
from pathlib import Path

from paired_regenerate import schedule, summarize, validate
from paired_reuse import clone
from paired_matrix import costs, price
from paired_summary import fresh, reuse, startup
from paired_variation import analyze


def persist(path, rows):
    with path.open("w", encoding="utf8", newline="") as f:
        writer = csv.DictWriter(f, list(rows[0]), lineterminator="\n")
        writer.writeheader()
        writer.writerows(rows)
    return path


class ProtocolTest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.path = Path(tmp.name)

    def test_scratch_only(self):
        source = self.path / "src.sqlite"
        with closing(sqlite3.connect(source)) as conn:
            conn.executescript(
                """
                CREATE TABLE vectors_v1(slot TEXT);
                INSERT INTO vectors_v1 VALUES ('q-1'),('project:readme.md');
                CREATE TABLE graphs_v1(x);
                INSERT INTO graphs_v1 VALUES(1);
                CREATE TABLE query_order_v1(x);
                INSERT INTO query_order_v1 VALUES(1);
                """
            )

        def counts(path):
            with closing(sqlite3.connect(path)) as conn:
                return [
                    conn.execute("select count(*) from " + k).fetchone()[0]
                    for k in ("vectors_v1", "graphs_v1", "query_order_v1")
                ]

        for cold in (False, True):
            target = self.path / ("copy-" + str(cold))
            clone(source, target, cold)
            self.assertEqual(counts(target), [int(not cold), 0, 0])
        self.assertEqual(counts(source), [2, 1, 1])

    def test_reuse_checks_order_digest_and_capacity(self):
        values = [
            dict(
                round=0,
                phase=p,
                arm=a,
                model="gemma",
                case=k,
                position=(p + a) % 2,
                ms=1,
                occupied=2,
                encoded=1 - p,
                reused=1 + p,
                sha256=hashlib.sha256(str(k).encode()).hexdigest(),
            )
            for p in range(2)
            for a in range(2)
            for k in range(2)
        ]

        def read(v):
            return reuse(persist(self.path / "check.csv", v))

        self.assertEqual([x["encoded"] for x in read(values)], [2, 2, 0, 0])
        for k, v in (
            ("position", 1),
            ("occupied", 129),
            ("case", 0),
            ("sha256", "a" * 64),
            ("encoded", 2),
        ):
            with self.subTest(field=k), self.assertRaises(AssertionError):
                read([*values[:-1], dict(values[-1], **{k: v})])
        with self.assertRaises(AssertionError):
            read(values[:-1])

    def test_fresh_checks_misses_and_policies(self):
        rows = [
            dict(
                case=2,
                arm=a,
                vector_misses=1,
                docs=1,
                results="p00000.md",
                rank=1,
                judge=("true" if i == 1 else "skip"),
                judge_ms=3 if i == 1 else 0,
                wire_tokens=5,
                position=i,
                ms=5,
                attempt=1,
                placeholder=0,
            )
            for i, a in enumerate(("auto", "gated", "minimum"))
        ]

        def read(v):
            return fresh(persist(self.path / "check.csv", v))

        self.assertEqual([x["called"] for x in read(rows)], [0, 1, 0])
        for k, v in (
            ("judge", "true"),
            ("position", 1),
            ("vector_misses", 0),
            ("rank", 2),
            ("attempt", 0),
        ):
            with self.subTest(field=k), self.assertRaises(AssertionError):
                read([dict(rows[0], **{k: v}), *rows[1:]])
        for altered in (rows[:-1], rows + [rows[1]]):
            with self.assertRaises(AssertionError):
                read(altered)

    def test_startup_checks_order_output_and_vector_integrity(self):
        rows = [
            dict(
                case=i,
                inputs=9,
                mode="staged",
                order=i % 2,
                same_vectors=1,
                same_bytes=1,
                gold_before=1,
                gold_after=1,
                before_ms=5,
                after_ms=2,
                before_load=3,
                after_load=1,
                before_peak_kib=4096,
                after_peak_kib=2048,
                sha256=hashlib.sha256(bytes([i])).hexdigest(),
            )
            for i in range(3)
        ]

        def read(v):
            return startup(persist(self.path / "startup.csv", v))

        result = read(rows)
        self.assertEqual([r["inputs"] for r in result], [27, 27])
        self.assertEqual([r["faster"] for r in result], [0, 3])
        self.assertEqual(result[1]["peak_p50_mib"], 2)
        for key, v in [
            ("same_bytes", 0),
            ("same_vectors", 0),
            ("order", 1),
            ("case", 1),
            ("gold_after", 0),
            ("before_ms", "inf"),
            ("before_load", 0),
            ("after_peak_kib", "nan"),
        ]:
            with self.subTest(field=key), self.assertRaises(AssertionError):
                read(rows[:-1] + [dict(rows[-1], **{key: v})])

    def test_price_and_retrieval_costs(self):
        usage = dict(input=100, cache_read=300, cache_write=0, output=20)
        self.assertEqual(price(usage, None), "")
        self.assertEqual(
            price(usage, list(map(Decimal, ["0.03", "0.0006", "0", "0.12"]))),
            "0.0000055800",
        )
        for rate in ["NaN", "-0.001", "inf"]:
            with self.assertRaises(ValueError):
                price(usage, [Decimal(rate)] * 4)
        template = dict(
            case=0,
            first_rank="1",
            rank="1",
            first_docs=1,
            docs=1,
            results="p00001.md",
            first_tokens=10,
            tokens=10,
            first_wire=18,
            wire_tokens=18,
            judge="skip",
            reads=0,
            first_ms=1.0,
        )
        states = ["true", "false", "cached", "skip", "fallback"]
        data = [dict(template, case=i, judge=state) for i, state in enumerate(states)]
        records = {i: dict(ms=1.0) for i in range(len(data))}
        measurements = costs(data, records)
        self.assertEqual((measurements["calls"], measurements["failed"]), (3, 1))
        for k, v in [
            ("judge", "unknown"),
            ("reads", -1),
            ("first_docs", 2),
            ("first_ms", 2.0),
            ("wire_tokens", 12),
            ("first_rank", "0"),
        ]:
            with self.subTest(field=k), self.assertRaises(ValueError):
                costs([*data[:-1], dict(data[-1], **{k: v})], records)

    def test_differing_pairs_and_identical_controls(self):
        wiki = self.path / "wiki"
        wiki.mkdir()
        cases = []
        rows = []
        for i in range(4):
            name = f"p{i:05}.md"
            cases.append(
                dict(query=str(i), gold="project:" + name, answers=[str(i)], article=i)
            )
            (wiki / name).write_text(
                "---\ntitle: sample\n---\n" + str(i), encoding="utf8"
            )
            rows.append(dict(case=i, results=name, rank=1, ms=3))
        (self.path / "questions.json").write_text(json.dumps(cases), encoding="utf8")
        left = persist(self.path / "l.csv", rows)
        right = persist(
            self.path / "r.csv", [dict(rows[0], rank=0, results=""), *rows[1:]]
        )
        with self.assertRaises(ValueError):
            schedule(self.path, left, left, "m", 0, 1, 1)
        jobs, tasks = schedule(self.path, left, right, "m", 1, 2, 1)
        self.assertEqual((len(jobs), len(tasks)), (5, 8))
        self.assertEqual(tasks, schedule(self.path, left, right, "m", 1, 2, 1)[1])
        leading = {}
        result = []
        for first, second in zip(tasks[::2], tasks[1::2], strict=True):
            self.assertEqual(first[:3], second[:3])
            self.assertEqual(first[-1] == second[-1], first[1] == "control")
            leading.setdefault(first[2], []).append(first[3])
            for t in (first, second):
                rep, group, i, arm, pos, digest = t
                row = dict(
                    rep=str(rep),
                    sample=group,
                    arm=arm,
                    case=str(i),
                    digest=digest,
                    position=str(pos),
                    article=str(i),
                    model="deepseek-v4.1-flash-eco",
                    em="1",
                    char_f1="1.0",
                    seconds="2",
                    input="2",
                    cache_write="0",
                    cache_read="0",
                    output="1",
                    total="3",
                )
                validate(row, t)
                for bad in [
                    dict(total="4"),
                    dict(digest="0" * 64),
                    dict(seconds="-1"),
                    dict(input="-1", total="0"),
                    dict(char_f1="nan"),
                ]:
                    with self.assertRaises(ValueError):
                        validate({**row, **bad}, t)
                result.append(row)
        metrics = analyze(result, draws=50)
        self.assertEqual({r["sample"] for r in metrics}, {"change", "control"})
        self.assertTrue(all(r["pairs"] == 2 and r["em_pp"] == 0 for r in metrics))
        for invalid in [
            result[:-1],
            result + [result[-1]],
            [*result[:-1], dict(result[-1], article="10")],
            [*result[:-1], dict(result[-1], digest="a" * 64)],
            [
                dict(r, position=str(1 - int(r["position"]))) if r["rep"] == "1" else r
                for r in result
            ],
        ]:
            with self.assertRaises(ValueError):
                analyze(invalid, draws=10)
        self.assertTrue(all(set(seq) == {"left", "right"} for seq in leading.values()))
        out = self.path / "summary.csv"
        summarize(out, result)
        with out.open(encoding="utf8") as stream:
            self.assertEqual([r["tokens"] for r in csv.DictReader(stream)], ["6"] * 4)
        for invalid in (result[:-1], [*result, result[-1]]):
            with self.assertRaises(ValueError):
                summarize(out, invalid)


if __name__ == "__main__":
    unittest.main()
