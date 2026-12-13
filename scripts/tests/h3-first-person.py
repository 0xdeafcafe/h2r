"""Regression fixtures for the Halo 3 spawn capture verifier."""
import runpy
import unittest
from pathlib import Path

checks = runpy.run_path(str(Path(__file__).resolve().parents[1] / "h3-mp-check.py"))
check = checks["check_first_person"]


def spawn():
    def instance(path):
        palette = dict(matrices=1, axis_lengths=[0.99999, 1.00001])
        return dict(family="halo3", model_path=path, parts_drawn=1,
                    parts=[dict(drawn=True, palette=palette)])
    return dict(outcome="drawn", submitted=2,
                instances=[instance(r"halo3\objects\characters\player\fp\fp"),
                           instance(r"halo3\objects\weapons\item\fp_item")])


class CampaignCheckpoint(unittest.TestCase):
    def test_checks_storage_even_if_first_slot_stays_zero(self):
        written = checks["checkpoint_written"]
        start = dict(checkpoint=dict(slot=0, valid=[False, False]), saves=[])
        row = dict(checkpoint=dict(slot=0, valid=[False, False], saving=False, save_level=0),
                   saves=[{"seq": 8}])
        self.assertFalse(written(start, row))
        row["checkpoint"]["valid"][0] = True
        self.assertTrue(written(start, row))
        row["checkpoint"]["saving"] = True
        self.assertFalse(written(start, row))
        row["checkpoint"]["saving"] = False
        start["checkpoint"]["valid"][0] = True
        self.assertFalse(written(start, row))
        row["checkpoint"].update(slot=1, valid=[True, True])
        self.assertTrue(written(start, row))
        start["saves"] = [{"seq": 8}]
        self.assertFalse(written(start, row))


class FirstPerson(unittest.TestCase):
    def test_capture_separates_live_and_configured_colours(self):
        reply = dict(setting=dict(primary="steel", secondary="blue"),
                     live=dict(look=dict(primary="white", secondary="blue")),
                     pending=True, feature=True, profile=dict(name="private"))

        def read(method):
            self.assertEqual(method, "player.appearance")
            return reply

        colours = checks["arm_colours"](read)
        self.assertEqual(colours["setting"]["primary"], "steel")
        self.assertEqual(colours["live"]["primary"], "white")
        self.assertTrue(colours["pending"])
        self.assertNotIn("profile", colours)
        reply["live"] = None
        self.assertIsNone(checks["arm_colours"](read)["live"])

    def test_idle_timing_reads_the_active_level_globals(self):
        values = {"idle_time": [15, 45], "skip_fraction": 0.75}

        def field(method, *, tag, group, path):
            self.assertEqual((method, tag, group), ("edit.get", r"globals\globals", "matg"))
            return {"value": values[path.removeprefix("block_130[0].first_person_")]}

        self.assertEqual(checks["idle_timing"](field), [15, 45, 0.75])

    def test_complete_spawn(self):
        check(spawn())

    def test_missing_or_unsubmitted_parts(self):
        for field, value in (("family", "translated"), ("parts_drawn", 0), ("model_path", None)):
            with self.subTest(field=field), self.assertRaises(ValueError):
                frame = spawn()
                frame["instances"][0][field] = value
                check(frame)

    def test_collapsed_stretched_or_invalid_axes(self):
        for low, high in ((0, 1), (1, 1.5), (float("nan"), 1)):
            with self.subTest(low=low, high=high), self.assertRaises(ValueError):
                frame = spawn()
                frame["instances"][1]["parts"][0]["palette"]["axis_lengths"] = [low, high]
                check(frame)


if __name__ == "__main__":
    unittest.main()
