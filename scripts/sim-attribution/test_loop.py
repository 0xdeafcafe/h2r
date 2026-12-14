import json
import tempfile
import unittest
from pathlib import Path

from loop import compare


class LoopTests(unittest.TestCase):
    def test_full_hashes_are_checked_even_when_the_components_agree(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            report = {
                "ticks": 2, "nav": "loaded",
                "state_hashes_v1": [{"tick": 1, "gameplay": "a"}, {"tick": 2, "gameplay": "b"}],
                "state_components_v1": {"ticks": [{"tick": 1}, {"tick": 2}]},
                "wall": {"ms_per_tick": 6, "phantom_build_ms_per_tick": .5, "bots_ms_per_tick": .2},
                "tick_phases": {"loop_ms_per_tick": 6, "tick_ms_per_tick": 5,
                                "outside": {"gaps": 1, "ms_per_gap": .9, "boundary_ms_per_tick": .1,
                                            "rows": [{"name": "host", "ms_per_tick": .9}]}},
            }
            for arm in ("base", "fast"):
                path = root / "job" / "sim" / f"{arm}-r1" / "report.json"
                path.parent.mkdir(parents=True)
                path.write_text(json.dumps(report))
            base, fast = compare(root, 1, 2)
            self.assertEqual(base, fast)
            self.assertEqual(base["gap"], 1)
            with self.assertRaisesRegex(ValueError, "base-r2"):
                compare(root, 2, 2)
            report["state_hashes_v1"][1]["gameplay"] = "c"
            path.write_text(json.dumps(report))
            with self.assertRaisesRegex(ValueError, "differs at tick 2"):
                compare(root, 1, 2)
            report["tick_phases"]["outside"]["ms_per_gap"] = 0
            path.write_text(json.dumps(report))
            with self.assertRaisesRegex(ValueError, "reconcile"):
                compare(root, 1, 2)


if __name__ == "__main__":
    unittest.main()
