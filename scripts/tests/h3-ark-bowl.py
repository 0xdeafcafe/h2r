"""Run with python3 -I scripts/tests/h3-ark-bowl.py. No game required."""
import contextlib
import io
import json
from pathlib import Path
import runpy
import tempfile
import unittest

check = runpy.run_path(str(Path(__file__).resolve().parents[1] / "h3-mp-check.py"))
GATES = check["ARK_GATES"]
CHAPTER = "070_chapter_installation"


class Game:
    """Only player position changes are accepted. All game observations are fixtures."""

    def __init__(self, folder, defect):
        self.frame = folder / "frame.png"
        self.frame.write_bytes(b"fixture")
        self.defect = defect
        self.tick = 220
        self.step = -1
        self.log = []
        self.saved = False
        self.slot = None
        self.arrival = False
        self.squads = [dict(index=i, name=name, starts=starts, actors=0)
                       for i, (name, starts, _) in enumerate(check["ARK_ROWS"])]
        for i in range(2):
            self.event(f"cs_lz_pelican_{i}_landing", 203, [hex(i + 100)], 16, True)

    def event(self, script, index, args, tick, result=None):
        out = None if result is None else dict(type="boolean" if type(result) is bool else "short", value=result)
        self.log.append(dict(seq=len(self.log), tick=tick, index=index, args=args, script=script, result=out))

    def advance(self, ticks):
        self.tick += ticks
        if self.step == -1 and self.tick >= 900 and not self.arrival:
            self.arrival = True
            for i in range(2):
                script = f"cs_lz_pelican_{i}_landing"
                unit = hex(i + 100)
                at = (100 if self.defect == "early" else 600) + i * 120
                self.event(script, 207, [unit], at, True)
                self.event(script, 199, [unit], at, 0 if self.defect == "stalled" else 100)
            self.event(CHAPTER, 588, [], 823)
            self.event(CHAPTER, 751, ["0"], 823)
            self.slot = 0
        elif self.step == 3 and self.saved and self.defect != "stale":
            self.slot = 1
        elif self.step >= 0:
            volume = GATES[self.step][0]
            script = "lz_player_progression" if self.step in (0, 2, 3, 4) else "b1_player_progression"
            self.event(script, 33, [hex(volume)], self.tick - 12, self.defect != "no_hit")
            if self.defect == "early_actor" and self.step == 1:
                self.squads[1]["actors"] = 1
            if self.defect == "early_place" and self.step == 1:
                self.event("bowl_1", 290, ["0x0"], self.tick - 1)
            if self.step == 3 and not self.saved:
                self.saved = True
                self.event("bowl_1", 588, [], self.tick - 10)
                for n, index in enumerate((0, 1, 2, 3, 4, 5, 7)):
                    tick = self.tick - 10 + (0 if self.defect == "burst" else n)
                    self.event("bowl_1", 290, [hex(index)], tick)
                    self.squads[index]["actors"] = (5, 3, 2, 2, 2, 1, 0, 2)[index]
                if self.defect == "missing":
                    self.squads[1]["actors"] -= 1

    def __call__(self, method, **params):
        if method == "session.status":
            return dict(at=dict(mode="campaign", phase="gameplay", map="070_waste"))
        if method == "edit.tags":
            return dict(scenario=1, tags=[dict(tag=1, name=r"halo3\levels\solo\070_waste\070_waste")])
        if method == "session.wait":
            self.advance(params["until"]["ticks"])
            return {}
        if method == "sim.state.set":
            self.step += 1
            assert params == dict(player="player.0", exact=True, pos=list(GATES[self.step][3]))
            return {}
        if method == "sim.view":
            return {"player": {"0": dict(unit="abc", health=1, physics={"airborne": False},
                                        pos=[*GATES[self.step][3][:2], GATES[self.step][4]])}}
        if method == "collision.trace":
            assert params["flags"] == 1 and params["delta"] == [0, 0, -1]
            floor = next(h for _, _, _, p, h in GATES if list(p[:2]) == params["start"][:2])
            return dict(hit_type=1, fraction=params["start"][2] - floor + (0.1 if self.defect == "floor" else 0))
        if method == "hs.globals":
            lz, bowl = (0, 0) if self.step < 0 else GATES[self.step][1:3]
            if self.defect == "bypass" and self.step == 6:
                bowl = 40
            rows = {"g_insertion_index": 1, "s_lz_progression": lz, "s_b1_progression": bowl}
            return dict(globals=[dict(name=k, value=dict(number=v)) for k, v in rows.items()] + [
                dict(name=f"b_lz_pelican_{i}_arrived", value=dict(boolean=self.arrival and self.defect != "timeout"))
                for i in range(2)])
        if method == "hs.calls":
            return dict(calls=self.log[params["since"] + int(self.defect == "lost"):], next=len(self.log))
        if method == "hs.faults":
            return dict(faults=["VM fault"] if self.defect == "fault" else [])
        if method == "campaign.checkpoint":
            return dict(tick=self.tick, slot=self.slot, valid=[self.slot is not None, self.slot == 1],
                        save_level=0, saving=False, revert_requested=False)
        if method == "world.ai":
            return dict(globals=dict(on=True, initialised=True),
                        actors=[dict(unit="same" if self.defect == "duplicate" else f"{s['index']}.{i}",
                                     squad=s["index"]) for s in self.squads for i in range(s["actors"])])
        if method == "sim.ai.squads":
            return dict(squads=[dict(s) for s in self.squads])
        if method == "render.capture":
            return dict(path=str(self.frame))
        raise AssertionError(f"unexpected API method {method}")


class ArkBowl(unittest.TestCase):
    def verify(self, defect=None, failure=None, case="halo1:halo3/070_waste"):
        with tempfile.TemporaryDirectory() as temp, contextlib.redirect_stdout(io.StringIO()):
            folder = Path(temp)
            game = Game(folder, defect)
            with self.assertRaisesRegex(ValueError, failure) if failure else contextlib.nullcontext():
                check["ark_bowl"](game, case, folder)
            report = json.loads((folder / "halo1-ark-bowl.json").read_text())
            self.assertEqual(report["complete"], failure is None)
            if not failure:
                self.assertEqual(game.slot, 1)
                self.assertEqual([row["label"] for row in report["samples"] if row["label"].isdigit()],
                                 "136 139 137 274 275 138 140 273 215 141".split())
                self.assertEqual(len(list(folder.glob("halo1-ark-*.png"))), 3)

    def test_normal_and_delayed_checkpoint(self):
        self.verify()

    def test_after_floodgate_keeps_the_ark_session(self):
        self.verify(case="halo1:halo3/050_floodvoi")

    def test_incomplete_or_false_proof_never_passes(self):
        for defect, message in [("timeout", "arrival flags"), ("stalled", "touchdown"), ("early", "touchdown"),
                                ("bypass", "controls"), ("no_hit", "volume test"), ("early_place", "before LZ"),
                                ("early_actor", "live Bowl 1 actors"), ("burst", "sequence"), ("missing", "actors"), ("duplicate", "repeated"),
                                ("stale", "completed checkpoint"), ("floor", "collision floor"),
                                ("lost", "call history"), ("fault", "script fault")]:
            with self.subTest(defect=defect):
                self.verify(defect, message)


if __name__ == "__main__":
    unittest.main()
