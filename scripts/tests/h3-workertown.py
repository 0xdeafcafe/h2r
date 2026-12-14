"""Run with python3 -I scripts/tests/h3-workertown.py. No game required."""
import contextlib
import io
import json
from pathlib import Path
import runpy
import tempfile
import unittest

route = runpy.run_path(str(Path(__file__).resolve().parents[1] / "h3-mp-check.py"))["workertown_route"]


class Mission:
    """A simulated forward walk is the only way to activate switch 4."""

    def __init__(self, fail=None):
        self.fail = fail
        self.n = 1
        self.walks = 0
        self.placed = []

    def __call__(self, method, **args):
        if method == "campaign.route":
            links = [] if self.fail == "missing" else [{"volume": 4, "from": 0, "to": 1}]
            return {"route": [{"trigger": f"tv_wt_{i:02}", "centre": [i, 0, 0]}
                              for i in range(1, 15)], "switches": links}
        if method == "sim.view":
            unit = "second" if self.n == 10 and self.fail == "respawn" else "first"
            pos = [-89.9, 8.1, -0.5] if self.n == 10 else [-97.331, 8.108, -0.5]
            return {"at": {}, "player": {"0": {"pos": pos, "unit": unit, "health": 1.0,
                                                "physics": {"airborne": False}}}}
        if method == "hs.globals":
            control = 9 if self.n == 10 and self.fail == "control" else self.n
            return {"globals": [{"name": "g_wt_obj_control", "value": {"number": control}}]}
        if method == "hs.calls":
            return {"calls": [{"seq": i} for i in range(self.n)]}
        if method == "hs.faults":
            return {"faults": ["fault"] if self.fail == "fault" else []}
        if method == "campaign.checkpoint":
            return {"slot": 0, "valid": [self.n > 1], "saving": False, "save_level": 0}
        if method == "probe.move":
            assert self.n == 9 and args["steps"][1]["left"] == [0, 1]
            self.walks += 1
            self.n = 10
            start = [-97.331, 8.108, -0.5]
            end = start if self.fail == "stuck" else [-89.9, 8.1, -0.5]
            return {"initial": {"position": start},
                    "ticks": [{"position": end} for _ in range(args["ticks"])]}
        if method == "sim.state.set":
            if "facing" in args:
                assert self.n == 9 and "pos" not in args and args["facing"][0] > 0.99
                return {}
            self.n = args["pos"][0]
            self.placed.append(self.n)
            if self.n == 11 and self.fail == "placement":
                raise RuntimeError("PLAYER_PLACE_NEAR refused")
            assert self.n != 10, "placed directly into transfer 4"
            return {}
        if method == "session.wait":
            return {}
        if method == "sim.bsps":
            active = int(self.n >= 10 and self.fail != "switch")
            return {"active": active, "loaded": active}
        if method == "collision.trace":
            changed = self.n == 10 and self.fail == "height"
            return {"hit_type": int(self.fail != "floor"), "fraction": 0.6 if changed else 0.708}
        raise AssertionError(method)


class Workertown(unittest.TestCase):
    def exercise(self, game):
        with tempfile.TemporaryDirectory() as tmp, contextlib.redirect_stdout(io.StringIO()):
            route(game, "halo1:halo3/050_floodvoi", Path(tmp))
            return json.loads((Path(tmp) / "halo1-workertown-route.json").read_text())

    def test_walk_once_and_keep_the_remaining_gates(self):
        game = Mission()
        results = self.exercise(game)
        self.assertEqual(game.walks, 1)
        self.assertNotIn(10, game.placed)
        self.assertEqual(results["samples"][-1]["control"], 14)
        self.assertEqual(results["warehouse_switch"]["after"]["loaded"], 1)

    def test_transfer_evidence_is_required(self):
        for failure, reason in (("missing", "switch 4"), ("switch", "automatic transfer"),
                                ("stuck", "transfer walk missed"),
                                ("floor", "missing retained floor"), ("height", "floor changed"),
                                ("fault", "automatic transfer"), ("respawn", "player or retained"),
                                ("control", "objective stalled")):
            with self.subTest(failure=failure), self.assertRaisesRegex(ValueError, reason):
                self.exercise(Mission(failure))

    def test_other_placement_refusals_propagate(self):
        with self.assertRaisesRegex(RuntimeError, "PLAYER_PLACE_NEAR"):
            self.exercise(Mission("placement"))


if __name__ == "__main__":
    unittest.main()
