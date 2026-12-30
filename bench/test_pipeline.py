"""Tests for actual per-question elapsed time, retrieval assembly and restart checks."""

import tempfile
import unittest
from pathlib import Path

from paired_pipeline import completed, derive, files, valid
from paired_summary import write


class PipelineTest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        w = self.root / "wiki"
        w.mkdir()
        self.key = "project:p00001.md"
        self.cases = [dict(gold=self.key, article=4)]
        (w / "p00001.md").write_text("---\ntitle: a\n---\n# A\n본문\n", encoding="utf8")
        self.docs = files(self.root)
        self.row = dict(case="0", article="4", rank=0, wire_tokens=52, ms=1.5)

    def test_relative_binary_survives_paged_read(self):
        """A ./prefix must not disappear into PATH during oversized follow-ups."""
        from contextlib import chdir
        import json
        from unittest.mock import patch
        from paired_resolve import resolve

        class Tokens:
            def encode(self, text, **kwargs):
                return type("Result", (), {"ids": list(text)})

        exe = self.root / "local-exe"
        exe.touch()
        body = self.docs[self.key]
        replies = [
            dict(kind="outline", rows=[[1, 1, "A"]]),
            dict(kind="read", id=self.key, section=1, text=body[:2], next=2),
            dict(kind="read", id=self.key, section=1, text=body[2:]),
        ]

        def reply(cmd, env):
            self.assertEqual(Path(cmd[0]), exe)
            return json.dumps(replies.pop(0)).encode()

        with (
            chdir(self.root),
            patch("paired_resolve.subprocess.check_output", side_effect=reply),
        ):
            result = resolve(
                self.root,
                Path("./local-exe"),
                Tokens(),
                self.key,
                4096,
                None,
                self.root,
            )
        self.assertEqual(result[0], 3)
        self.assertEqual(result[3], len(body))
        self.assertFalse(replies)

    def test_oversize_requires_full_read(self):
        requested = []

        def follow(key):
            requested.append(key)
            return 3, 78, 7, 10

        value, content = derive(
            self.cases, self.docs, self.row, {"rows": [[self.key, None]]}, follow
        )
        self.assertEqual(requested, [self.key])
        self.assertEqual((value, content), (self.cases[0], ["# A\n본문\n"]))
        self.assertEqual(
            (
                self.row["rank"],
                self.row["first_rank"],
                self.row["reads"],
                self.row["lookup_ms"],
                self.row["wire"],
            ),
            (1, 0, 3, 8.5, 130),
        )
        for data in [
            [[self.key, "wrong"]],
            [["global:p00001.md", None]],
            [[self.key, None], [self.key, None]],
        ]:
            with self.assertRaises(ValueError):
                derive(self.cases, self.docs, self.row, {"rows": data}, follow)

    def test_reporting_keeps_repeated_prompts_and_checks_delivery(self):
        # Three separate answers. Two see the exact same paragraph.
        from paired_pipeline import digest
        from paired_pipeline_report import load, report
        from paired_report import write
        import json

        root = self.root
        ckpt = root / "checkpoint"
        ckpt.mkdir()
        fixture = json.dumps(self.cases).encode()
        (root / "questions.json").write_bytes(fixture)
        profile = "example/deepseek-v4.1-flash-eco:xhigh"
        config = dict(
            version=1,
            questions=digest(fixture),
            paragraphs=digest(json.dumps(self.docs, sort_keys=True).encode()),
            seed=0,
            budget=4096,
            model=profile,
        )
        (ckpt / "protocol.json").write_text(json.dumps(config), encoding="utf8")
        items = []
        for pos, arm in enumerate(("auto", "gated", "minimum")):
            bodies = [self.docs[self.key]] if pos < 2 else []
            h = digest(
                json.dumps([profile, self.cases[0], bodies], sort_keys=True).encode()
            )
            items.append(
                dict(
                    dict(self.row, rank=int(bool(bodies))),
                    arm=arm,
                    model="deepseek-v4.1-flash-eco",
                    position=pos,
                    input=12,
                    cache_read=8,
                    cache_write=0,
                    output=3 + pos,
                    total=23 + pos,
                    em=int(pos == 0),
                    char_f1=float(pos == 0),
                    wall_s=1 + pos,
                    generation_s=0.7 + pos,
                    lookup_ms=1.5,
                    vector_misses=1,
                    delivered=len(bodies),
                    judge="skip",
                    digest=h,
                    results="p00001.md" if bodies else "",
                    oversize_id="",
                    reads=0,
                    attempt=1,
                    generation_attempts=1,
                    wire=52,
                )
            )
        part = ckpt / "part-0000.csv"
        write(part, items[:2])
        with self.assertRaises(ValueError):
            load(ckpt, root)
        write(part, items)
        summary, pairs = report(load(ckpt, root), draws=16)
        self.assertEqual([v["total"] for v in summary], [23, 24, 25])
        self.assertEqual([v["em"] for v in summary], [1, 0, 0])
        self.assertEqual([v["wall_s_per_question"] for v in pairs], [1, 1, 2])
        self.assertEqual([v["same_input_different_em"] for v in pairs], [1, 0, 0])
        self.assertEqual([v["changed_input_left_losses"] for v in pairs], [0, 0, 1])
        self.assertEqual([v["positions_second"] for v in summary], [0, 1, 0])
        self.assertEqual([v["wall_p99_s"] for v in summary], [1, 2, 3])
        self.assertFalse(any(v["wall_over_60s"] for v in summary))
        for k, v in [
            ("position", 1),
            ("digest", "f" * 64),
            ("rank", 0),
            ("results", ""),
            ("judge", "true"),
            ("attempt", 0),
        ]:
            with self.subTest(field=k):
                write(part, [dict(items[0], **{k: v}), *items[1:]])
                with self.assertRaises(ValueError):
                    load(ckpt, root)

    def test_checkpoint_requires_unique_completed_answers(self):
        r = dict(
            self.row,
            arm="gated",
            model="deepseek-v4.1-flash-eco",
            position=1,
            input=15,
            output=2,
            cache_read=20,
            cache_write=0,
            total=37,
            vector_misses=1,
            wire=55,
            em=0,
            char_f1=0.5,
            lookup_ms=50,
            wall_s=2.052,
            generation_s=2,
            judge="false",
            delivered=2,
            digest="3" * 64,
        )
        self.assertTrue(valid(r))
        for key, val in [
            ("total", 36),
            ("wall_s", 2.02),
            ("generation_s", float("inf")),
            ("model", "different"),
            ("vector_misses", 2),
            ("digest", "oops"),
            ("char_f1", float("nan")),
        ]:
            with self.subTest(field=key):
                self.assertFalse(valid(dict(r, **{key: val})))
        write(self.root / "part-0000.csv", [r])
        self.assertEqual(completed(self.root, self.cases), {("0", "gated")})
        write(self.root / "part-0001.csv", [r])
        with self.assertRaises(ValueError):
            completed(self.root, self.cases)
