"""Regression fixtures for the Halo 3 spawn capture verifier."""
import runpy
import unittest
from pathlib import Path

check = runpy.run_path(str(Path(__file__).resolve().parents[1] / "h3-mp-check.py"))["check_first_person"]


def spawn():
    def instance(path):
        palette = dict(matrices=1, axis_lengths=[0.99999, 1.00001])
        return dict(family="halo3", model_path=path, parts_drawn=1,
                    parts=[dict(drawn=True, palette=palette)])
    return dict(outcome="drawn", submitted=2,
                instances=[instance(r"halo3\objects\characters\player\fp\fp"),
                           instance(r"halo3\objects\weapons\item\fp_item")])


class FirstPerson(unittest.TestCase):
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
