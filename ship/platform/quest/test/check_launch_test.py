"""Check bounded startup confirmation without a headset or Android SDK."""

from contextlib import redirect_stdout
import io
import os
from pathlib import Path
import subprocess
import sys
import unittest
from unittest import mock

sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import check_launch as launch


def result(text, code=0):
    return subprocess.CompletedProcess([], code, stdout=text if not code else "", stderr=text if code else "")


def report(marker="", pid="123"):
    return result(f"since=1700000000\r\npid={pid}\r\n{marker}\r\n")


class LaunchTest(unittest.TestCase):
    def setUp(self):
        serial = mock.patch.dict(os.environ, ANDROID_SERIAL="chosen")
        self.addCleanup(serial.stop)
        serial.start()
        run = mock.patch.object(launch.subprocess, "run")
        self.addCleanup(run.stop)
        self.run = run.start()
        self.output = io.StringIO()
        stream = redirect_stdout(self.output)
        self.addCleanup(stream.__exit__, None, None, None)
        stream.__enter__()

    def test_wait_for_this_process_then_read_marker(self):
        self.run.side_effect = [report("starting 0"), result(""), report("frame 832")]
        launch.check(True)
        self.assertIn("0.83 s", self.output.getvalue())
        self.assertEqual(self.run.call_count, 3)
        wait = self.run.call_args_list[1]
        self.assertEqual(wait.args[0][:5], ["adb", "logcat", "--pid=123", "-T", "1700000000.000"])
        self.assertEqual(wait.kwargs["timeout"], 45)
        self.assertEqual(wait.kwargs["stdout"], subprocess.DEVNULL)

    def test_log_alone_never_proves_success(self):
        for final, error in [(report("starting 0"), "unconfirmed"), (report(), "unconfirmed"),
                             (report("failed 2"), "error"), (report("frame 1", "124"), "restarted"),
                             (report("frame 1", ""), "unconfirmed")]:
            with self.subTest(final=final.stdout):
                self.run.side_effect = [report(), result("First local game frame presented"), final]
                with self.assertRaisesRegex(SystemExit, error):
                    launch.check(True)

    def test_timeout_does_one_last_read(self):
        self.run.side_effect = [report(), subprocess.TimeoutExpired("adb", 45), report("frame 3432")]
        launch.check(True)
        self.assertEqual(self.run.call_count, 3)

    def test_historical_frame_is_labelled_when_closed_and_does_not_wait(self):
        os.environ.pop("ANDROID_SERIAL")
        self.run.return_value = report("frame 1111", "")
        launch.check(False)
        self.assertIn("App is closed.", self.output.getvalue())
        self.assertIn("Last launch", self.output.getvalue())
        self.run.assert_called_once()
        self.assertEqual(self.run.call_args.args[0][:3], ["adb", "-d", "shell"])

    def test_invalid_or_unavailable_reports(self):
        for bad, error in [(result("no-app"), "missing"), (result("no-data"), "incomplete"),
                           (result("other-device"), "not a Quest"), (result("unauthorized", 1), "USB debugging"),
                           (result("offline", 1), "USB headset"), (report("frame -1"), "verify"),
                           (report("frame 5\nfailed 7"), "verify"), (report("frame 3", "1;echo"), "verify")]:
            with self.subTest(bad=bad):
                self.run.return_value = bad
                with self.assertRaisesRegex(SystemExit, error):
                    launch.check(False)
        os.environ.pop("ANDROID_SERIAL")
        with self.assertRaisesRegex(SystemExit, "No headset"):
            launch.check(True)


if __name__ == "__main__":
    unittest.main()
