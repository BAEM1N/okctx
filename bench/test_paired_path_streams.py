import contextlib
import io
import itertools
import json
import tempfile
import unittest
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import patch

if __package__:
    from . import paired_path_streams as s
else:
    import paired_path_streams as s


class Fixture(unittest.TestCase):
    def test_unchanged_source_and_digest(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp).resolve()
            _, names = s.pages.generate(root, 200)
            source = root / "okf"
            digest = s.pages.digest(source, names)
            state = s.check_source(source, 200, digest)
            self.assertEqual(state[:2], (names, digest))
            self.assertEqual(s.check_source(source, 200, digest), state)
            f = source / names[0]
            f.write_text("different\n", encoding="utf-8")
            with self.assertRaises(ValueError):
                s.check_source(source, 200, digest)

    def test_links_and_unexpected_files_rejected(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp).resolve()
            s.pages.generate(root, 200)
            source = root / "okf"
            (root / "alias").hardlink_to(source / "small/item000001.md")
            with self.assertRaisesRegex(ValueError, "synthetic document"):
                s.check_source(source, 200, None)
            (source / "other/link").symlink_to(root / "alias")
            with self.assertRaisesRegex(ValueError, "links"):
                s.check_source(source, 200, None)

    def test_output_must_not_overlap_input(self):
        with tempfile.TemporaryDirectory() as tmp:
            flags = [word for label in s.LABELS for word in ("--" + label, "/bin/true")]
            with contextlib.redirect_stderr(io.StringIO()), self.assertRaises(SystemExit):
                s.options([*flags, "--source", tmp, "--out", str(Path(tmp) / "results")])
            self.assertFalse((Path(tmp) / "results").exists())

    def test_require_complete_rotation(self):
        flags = [word for label in s.LABELS for word in ("--" + label, "/bin/true")]
        with tempfile.TemporaryDirectory() as tmp:
            with contextlib.redirect_stderr(io.StringIO()), self.assertRaises(SystemExit):
                s.options([*flags, "--out", tmp, "--streams", "5"])


class Design(unittest.TestCase):
    def test_all_six_orders(self):
        schedule = s.rotations(829)
        self.assertEqual(schedule, s.rotations(829))
        for case in s.CASES:
            self.assertEqual(set(schedule[case]), set(itertools.permutations(s.LABELS)))

    def test_fixed_varying_and_mixed_keys(self):
        def keys(case, block):
            return [q["query"] for q in s.sequence(case, 50000, block, 128)]
        for case in ("filename", "middle", "missing", "korean_rare"):
            self.assertEqual(len(set(keys(case, 0))), 128)
            self.assertCountEqual(keys(case, 0), keys(case, 1))
            self.assertNotEqual(keys(case, 0), keys(case, 1))
        for case in ("filename_repeat", "common", "two_ascii", "two_korean", "common_count"):
            self.assertEqual(len(set(keys(case, 0))), 1)
        mixed = list(s.sequence("mixed", 50000, 0, 128))
        self.assertTrue(any(q.get("count") for q in mixed))
        self.assertTrue(any(q.get("under") == "project:small/" for q in mixed))
        self.assertTrue(any(q.get("path") == "prefix" for q in mixed))

    def test_stream_diagnostics_follow_projection_order(self):
        trace = (b"sqlite paths: filter=prefix projection=id\n"
                 b"sqlite paths: packed pages loaded=1 skipped=20 reused=3\n"
                 b"sqlite paths: filter=contains projection=count\n")
        self.assertEqual(s.parse_trace(trace, 2), [None, {"loaded": 1, "skipped": 20, "reused": 3}])
        with self.assertRaises(ValueError):
            s.parse_trace(trace, 3)

    def test_position_boundaries(self):
        self.assertEqual([s.window(x) for x in (0, 1, 2, 3, 6, 7, 32, 33, 128)],
                         ["process", "first", "second", "3-6", "3-6", "7-32", "7-32", "33+", "33+"])

    def test_byte_mismatch_rejected_even_if_json_is_equal(self):
        q, answer = s.pages.turn("absent"), {"kind": "path", "rows": []}
        raw = (json.dumps(answer) + "\n").encode()
        replies = {label: (raw, 1.2) for label in s.LABELS}
        self.assertEqual(s.frame("missing", 0, 1, q, answer, replies)["bytes"], len(raw))
        replies["candidate"] = (raw[:-1] + b" \n", 1.2)
        with self.assertRaises(ValueError):
            s.frame("missing", 0, 1, q, answer, replies)

    def test_paired_blocks_not_individual_frames(self):
        samples = []
        usage = []
        for i in range(2):
            per_process = {label: {"cpu_ms": 5, "rss": {"3-6": {"peak_kib": 128,
                                                                 "resident_kib": 84}}}
                           for label in s.LABELS}
            usage.append(dict(case="filename", mode="stream", block=i, usage=per_process))
            for t in [1, 2, 3, 4]:
                samples.append(dict(phase="3-6", case="filename", block=i,
                                    ms={"baseline": t + 6, "reference": t + 2, "candidate": t + i}))
        summaries, cpu = s.aggregate(samples, usage)
        self.assertEqual(summaries[0]["baseline"]["n"], 8)
        self.assertEqual(summaries[0]["reference"]["peak_kib"]["n"], 2)
        self.assertEqual(summaries[0]["paired"]["candidate_minus_reference"],
                         {"blocks": 2, "faster_blocks": 2, "median_ms": -1.5})
        self.assertEqual(summaries[0]["paired"]["candidate_minus_baseline"]["median_ms"], -5.5)
        self.assertEqual(cpu[0]["candidate"]["n"], 2)

    def test_expiring_snapshot_uses_ordinary_watch_only(self):
        with patch.object(s.c, "status", side_effect=[{"checked": 1, "revision": 3},
                                                       {"checked": 100, "revision": 3}]), \
                patch.object(s.time, "time", return_value=100), \
                patch.object(s.warm, "standalone", return_value=(b'{"kind":"checked"}', {})) as call:
            state, _ = s.validate_snapshot(None, None, None, Path("source"))
            self.assertEqual(state["revision"], 3)
            self.assertEqual(call.call_args.args[-1], ["watch", "--once", "--markdown", "source"])

    def test_trial_collects_three_equal_arms(self):
        config = SimpleNamespace(size=200, requests=6, out=Path("."),
                                 baseline=Path("base"), reference=Path("ref"), candidate=Path("new"))
        run = s.Run(config, None, Path("docs"), [])
        replies = [(b'{"kind":"path","rows":[]}\n', 0.25)] * 6
        with patch.object(s, "validate_snapshot", return_value=(None, None)), \
                patch.object(s.c, "status", return_value=None), \
                patch.object(s, "stream", return_value=(replies, {"cpu_ms": 1, "rss": {}})) as stream:
            run.trial("stream", "missing", 0, io.StringIO(), io.StringIO())
        self.assertEqual(stream.call_count, 3)
        self.assertEqual([r["phase"] for r in run.records], ["first", "second", "3-6", "3-6", "3-6", "3-6"])
        self.assertEqual(set(run.processes[0]["order"]), set(s.LABELS))


if __name__ == "__main__":
    unittest.main()
