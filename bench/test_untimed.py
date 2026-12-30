"""Exercise the OMP runners without starting the agent or a model."""

import json
import tempfile
import unittest
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import patch

import qa_answer


class SlowCompletion(unittest.TestCase):
    def test_answer_waits_and_counts_full_elapsed_time(self):
        message = dict(
            type="message_end",
            message=dict(
                role="assistant",
                stopReason="stop",
                model="provider/DeepSeek-v4.1-flash-eco",
                content=[dict(text="서울")],
                usage=dict(input=14, cacheRead=5, output=2, totalTokens=21),
            ),
        )
        proc = SimpleNamespace(
            stdout=json.dumps(message).encode(), stderr=b"", returncode=0
        )
        with (
            tempfile.TemporaryDirectory() as tmp,
            patch.object(qa_answer, "Path", return_value=Path(tmp)),
            patch.object(qa_answer.subprocess, "run", return_value=proc) as invoke,
            patch.object(qa_answer.time, "perf_counter", side_effect=[1.5, 904.25]),
        ):
            answer, model, elapsed, usage = qa_answer.generate("수도", ["서울"])
        self.assertEqual(answer, "서울")
        self.assertEqual(model, "DeepSeek-v4.1-flash-eco")
        self.assertEqual(elapsed, 902.75)
        self.assertEqual(usage, [14, 5, 0, 2, 21])
        invoke.assert_called_once()
        self.assertIsNone(invoke.call_args.kwargs.get("timeout"))
