import json
import tempfile
import unittest
from pathlib import Path

from loop import compare


class LoopTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.job = self.root / "job"
        flags = ["impl.sim.phantom-journal", "impl.sim.null-scene", "impl.sim.bot-edges"]
        self.summary = {"repeat": 1, "arms": [
            {"name": "base", "steps": 1, "failed": 0, "features": ",".join("-" + f for f in flags)},
            {"name": "fast", "steps": 1, "failed": 0, "features": ",".join(reversed(flags))},
        ]}
        self.initial = {
            "time.tick": "1", "rng.seed": "0x1", "world.bsp": "0",
            "world.flags": "stats=true cinematic=false",
            "havok.world": "hash=cf289f0fd6aae1b6 bodies=20 constraints=0 pairs=17 heap=29152",
            "team.00.score": "0", "team.01.score": "0",
        }
        for slot in range(4):
            self.initial[f"player.{slot:02}.id"] = f"index={slot} datum=0x1 unit=0x2 team={slot % 2}"
            self.initial[f"player.{slot:02}.stats"] = "score=0 kills=0 deaths=0 assists=0 suicides=0"
        self.rows = [{"tick": 1, "changed": self.initial}, {"tick": 2, "changed": {"time.tick": "2"}}]
        self.report = {
            "ticks": 2, "nav": "loaded",
            "state_hashes_v1": [{"tick": 1, "gameplay": "a" * 16}, {"tick": 2, "gameplay": "b" * 16}],
            "state_components_v1": {"ticks": self.rows},
            "wall": {"ms_per_tick": 6, "phantom_build_ms_per_tick": .5, "bots_ms_per_tick": .2},
            "tick_phases": {"loop_ms_per_tick": 6, "tick_ms_per_tick": 5,
                            "outside": {"gaps": 1, "ms_per_gap": .9, "boundary_ms_per_tick": .1,
                                        "rows": [{"name": "host", "ms_per_tick": .9}]}},
        }

    def check(self, fast=None, *, integrated=False):
        for arm, report in (("base", self.report), ("fast", fast or self.report)):
            path = self.job / "sim" / f"{arm}-r1" / "report.json"
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(json.dumps(report))
        (self.job / "sim-summary.json").write_text(json.dumps(self.summary))
        return compare(self.root, 1, 2, integrated=integrated)

    def test_deltas_keep_values_and_gameplay_is_compared_separately(self):
        base, fast = self.check()
        self.assertEqual(base, fast)
        self.assertEqual(base["gap"], 1)
        other = json.loads(json.dumps(self.report))
        other["state_hashes_v1"][1]["gameplay"] = "c" * 16
        with self.assertRaisesRegex(ValueError, "differs at tick 2"):
            self.check(other)
        other = json.loads(json.dumps(self.report))
        other["state_components_v1"]["ticks"][1]["changed"]["rng.seed"] = "0xf"
        with self.assertRaisesRegex(ValueError, "state_components_v1 differs"):
            self.check(other)

    def test_integrated_requires_explicit_opposite_settings_and_no_loop_observers(self):
        with self.assertRaisesRegex(ValueError, "explicit switches"):
            self.check(integrated=True)
        for arm in self.summary["arms"]:
            prefix = "-" if arm["name"] == "base" else ""
            for name in ("bot-overlap", "verify-worker", "tick-havok", "tick-walks",
                         "tick-trees", "tick-views", "tick-heap"):
                arm["features"] += f",{prefix}impl.sim.{name}"
            arm["features"] += ",-impl.sim.loop-items"
        self.check(integrated=True)
        with self.assertRaises(ValueError):
            self.check()
        for arm in self.summary["arms"]:
            correct = arm["features"]
            for wrong in (correct.replace("-impl.sim.loop-items", "impl.sim.loop-items"),
                          correct.replace("impl.sim.tick-views", "impl.sim.tick-heap"),
                          correct.replace("impl.sim.verify-worker", "impl.sim.component-worker")):
                arm["features"] = wrong
                with self.assertRaisesRegex(ValueError, "explicit switches"):
                    self.check(integrated=True)
            arm["features"] = correct

    def test_matching_empty_reports_fail(self):
        for row in self.rows:
            row.pop("changed")
        with self.assertRaisesRegex(ValueError, "missing component values"):
            self.check()
        self.rows[0]["changed"] = {}
        with self.assertRaisesRegex(ValueError, "missing component values"):
            self.check()

    def test_missing_and_unreadable_initial_components_fail(self):
        for key in self.initial.copy():
            saved = self.initial.pop(key)
            with self.subTest(key=key), self.assertRaisesRegex(ValueError, "missing initial"):
                self.check()
            self.initial[key] = saved
        for value in ["", "unreadable", "hash=abc", "-", "none"]:
            self.initial["havok.world"] = value
            with self.subTest(value=value), self.assertRaises(ValueError):
                self.check()

    def test_invalid_later_deltas_and_digests_fail(self):
        delta = self.rows[1]["changed"]
        for key, value in (("time.tick", "1"), ("havok.world", "unreadable"),
                           ("rng.seed", "-"), ("world.flags", "")):
            self.rows[1]["changed"] = {**delta, key: value}
            with self.subTest(key=key), self.assertRaises(ValueError):
                self.check()
        self.rows[1]["changed"] = delta
        self.report["state_hashes_v1"][1]["gameplay"] = "x"
        with self.assertRaisesRegex(ValueError, "malformed gameplay"):
            self.check()

    def test_arm_names_alone_do_not_prove_switch_settings(self):
        base, fast = self.summary["arms"]
        correct = fast["features"]
        for wrong in (None, base["features"], correct.split(",")[0], correct + ",-impl.sim",
                      correct + ",impl.sim.loop-items", correct + ",impl.sim.component-worker"):
            fast["features"] = wrong
            with self.subTest(wrong=wrong), self.assertRaises(ValueError):
                self.check()
        fast["features"] = correct + ",impl.sim.loop-items"
        base["features"] += ",impl.sim.loop-items"
        self.check()
        fast["failed"] = 1
        with self.assertRaisesRegex(ValueError, "failed"):
            self.check()

    def test_missing_repeats_and_invalid_times_fail(self):
        self.check()
        with self.assertRaisesRegex(ValueError, "repeats"):
            compare(self.root, 2, 2)
        self.report["tick_phases"]["outside"]["ms_per_gap"] = 0
        with self.assertRaisesRegex(ValueError, "reconcile"):
            self.check()


if __name__ == "__main__":
    unittest.main()
