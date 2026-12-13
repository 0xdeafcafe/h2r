"""Check the recorder's frame and audio timing without a running game."""

import importlib.util
import io
import pathlib
import struct
import unittest
from contextlib import nullcontext
from unittest.mock import patch

spec = importlib.util.spec_from_file_location(
    "recorder", pathlib.Path(__file__).with_name("agent-record.py")
)
recorder = importlib.util.module_from_spec(spec)
spec.loader.exec_module(recorder)


class Recording(unittest.TestCase):
    def test_a_dropped_picture_holds_the_previous_frame_without_losing_sound(self):
        ticks = 13
        calls = []

        def call(method, **params):
            if method == "session.status":
                return dict(at=dict(tick=50, present=400))
            if method == "session.step":
                calls.append(params["ticks"])
                return
            self.assertEqual(method, "audio.pcm")
            if not params:
                return dict(next=100)
            start = params["from"]
            end = 100 + 1600 * sum(calls)
            stop = min(end, start + 4096)
            return {"from": start, "next": stop, "end": end, "rate": 48000,
                    "channels": 2, "samples": [40, -40] * (stop - start)}

        def pictures(*_):
            # The first picture supplies both the size and frame zero. The feed
            # sees a repeated present, then a gap at frame 2.
            for i in [0, 1, 1, *range(3, ticks)]:
                yield 50 + i, 400 + i, (2, 2), bytes([i]) * 16

        pipe = io.BytesIO()
        with patch.object(recorder, "Agent"), patch.object(recorder, "pictures", pictures), \
                patch.object(recorder, "encoder", return_value=nullcontext(pipe)), \
                patch.object(recorder.subprocess, "run"):
            report = recorder.record(call, None, "out.mp4", ticks, "x264")
        self.assertEqual(calls, [1] * ticks)
        self.assertEqual(report["held"], 1)
        self.assertEqual(report["audio_frames"], ticks * 1600)
        self.assertEqual(list(pipe.getvalue()[::16]), [0, 1, 1, *range(3, ticks)])

    def test_pcm_checks_continuity_and_channel_order(self):
        block = {"from": 44, "next": 45, "end": 45, "rate": 48000,
                 "channels": 2, "samples": [-320, 120]}
        def call(*_, **params):
            return block
        with patch.object(recorder.wave, "Wave_write") as wav:
            self.assertEqual(recorder.pcm(call, 44, wav), 45)
            wav.writeframesraw.assert_called_once_with(struct.pack("<hh", -320, 120))
            with self.assertRaisesRegex(ValueError, "contiguous"):
                recorder.pcm(call, 43, wav)
            with self.assertRaisesRegex(ValueError, "Invalid audio cursor"):
                recorder.pcm(lambda *a, **k: dict(block, next=44), 44, wav)
            block["samples"].pop()
            with self.assertRaisesRegex(ValueError, "Incomplete"):
                recorder.pcm(call, 44, wav)


if __name__ == "__main__":
    unittest.main()
