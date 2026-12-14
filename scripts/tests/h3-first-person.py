"""Regression fixtures for the Halo 3 spawn capture verifier."""
import runpy
import unittest
from pathlib import Path
from unittest.mock import Mock, patch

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


class CampaignSettings(unittest.TestCase):
    def test_crows_nest_samples_the_command_centre_before_crossing_the_cave(self):
        for route, moving in ((True, 5), (False, 40)):
            steps = checks["spawn_walk_steps"](route)
            self.assertEqual(steps[0], {"ticks": 15})
            self.assertEqual(steps[1], {"left": [0, 1], "ticks": moving})
            self.assertEqual(sum(step["ticks"] for step in steps), 60)

    def test_campaign_does_not_inherit_mixed_axes_from_the_previous_case(self):
        axes = ["characters", "campaign.hud", "campaign.weapons", "campaign.vehicles",
                "campaign.bipeds", "campaign.gameplay"]
        values = {"game.sandbox." + axis: "halo2" for axis in axes}
        def put(method, key, value):
            self.assertEqual(method, "settings.set")
            values[key] = value
        checks["select_sandbox"](put, "halo3", False)
        self.assertEqual(values["game.sandbox"], "halo3")
        self.assertEqual(values["game.sandbox.characters"], "halo2")
        for game in ("halo1", "halo2", "halo3"):
            checks["select_sandbox"](put, game, True)
            self.assertEqual(values["game.sandbox"], game)
            self.assertEqual(values["game.sandbox.campaign"], game)
            for axis in axes:
                self.assertEqual(values["game.sandbox." + axis], "sandbox")


class EnemyRanks(unittest.TestCase):
    def test_jungle_walk_checks_the_live_captain_on_either_difficulty(self):
        squads = [dict(index=2, name="sq_jw_u_cov_01"), dict(index=3, name="sq_jw_u_cov_01_heroic")]
        tags = {"a": r"halo3\objects\characters\brute\ai\brute_captain_major_no_grenade",
                "b": r"halo3\objects\characters\brute\ai\brute_captain_no_grenade"}
        check_rank = checks["check_jungle_rank"]
        for i in (2, 3):
            check_rank(squads, [dict(squad=i, character="a"), dict(squad=4, character="b")], tags)
        for chars in ([], ["b"], ["unknown"], ["a", "a"]):
            with self.assertRaisesRegex(ValueError, "Captain Major"):
                check_rank(squads, [dict(squad=2, character=c) for c in chars], tags)


    def test_captain_needs_its_own_render_regions_even_with_the_correct_character(self):
        verify = checks["check_captain_appearance"]
        unit = "actor.0102abcd"
        markers = dict(owner="0102abcd", node_array=dict(readable=True, region_bytes=[1, 0, 0, 0, 0, 1]))
        verify(unit, markers)
        for invalid in (dict(markers, owner="0000abcd"),
                        dict(markers, node_array=dict(readable=False)),
                        dict(markers, node_array=dict(readable=True, region_bytes=[4, 0, 0, 0, 0, 0]))):
            with self.assertRaisesRegex(ValueError, "armor"):
                verify(unit, invalid)


class Movement(unittest.TestCase):
    def test_only_the_command_centre_opens_unarmed(self):
        check_loadout = checks["check_loadout"]
        base = r"halo3\levels\solo\020_base\020_base"
        check_loadout(base, True, {"ammo": []})
        with self.assertRaisesRegex(ValueError, "unexpected starting"):
            check_loadout(base, True, {"ammo": [1]})
        with self.assertRaisesRegex(ValueError, "no starting"):
            check_loadout(base, False, {"ammo": []})
        with self.assertRaisesRegex(ValueError, "no starting"):
            check_loadout(r"halo3\levels\solo\030_outskirts\030_outskirts", True, {})

    @staticmethod
    def jump():
        def row(t):
            flying = 6 <= t < 52
            state = dict(mode="airborne" if flying else "ground", grounded=not flying,
                         since_jump=0 if flying else 127, crouching=t > 70)
            return dict(position=[0, 0, 1 if flying else 0], airborne=False, store=dict(h3=state))

        return dict(model="halo3", initial=row(-1), ticks=[row(i) for i in range(80)])

    def test_ledge_capture_covers_the_whole_input_sequence(self):
        run = checks["last_resort_ledges"]
        call = Mock()
        with patch("builtins.print"), patch.dict(run.__globals__, check_ledge=Mock(return_value=(2, 1))):
            run(call, None)
        moves = [c.kwargs for c in call.call_args_list if c.args[0] == "probe.move"]
        self.assertEqual([m["ticks"] for m in moves], [40, 104, 104, 104, 104])
        for move in moves:
            self.assertEqual(sum(s["ticks"] for s in move["steps"]), move["ticks"])

    def test_ledge_needs_a_blocked_walk_and_sustained_landing(self):
        name, start, yaw, target = checks["LEDGES"][0]
        def trial(jump):
            ticks = []
            for t in range(104):
                air = jump and 26 <= t < 55
                state = dict(mode="airborne" if air else "ground", grounded=not air,
                             since_jump=0 if t == 26 else 127)
                y = start[1] + (0 if t < 20 else 0.08 if t < 26 else 2 if jump else 1)
                z = start[2] if not jump or t < 26 else target + (0.12 if air else 0)
                ticks.append(dict(position=[start[0], y, z], store=dict(h3=state)))
            return dict(model="halo3", ticks=ticks)
        for jump in (False, True):
            report = trial(jump)
            checks["check_ledge"](report, start, yaw, target, jump)
            with self.assertRaises(ValueError):
                checks["check_ledge"](report, start, yaw, target, not jump)
        report = trial(True)
        report["ticks"][25]["position"] = list(start)
        with self.assertRaisesRegex(ValueError, "six-tick approach"):
            checks["check_ledge"](report, start, yaw, target, True)
        for axis in range(3):
            report = trial(True)
            report["ticks"][-5]["position"][axis] -= 1.2
            with self.assertRaisesRegex(ValueError, "missed landing"):
                checks["check_ledge"](report, start, yaw, target, True)

    def test_registered_motor_flies_and_lands_while_guest_bit_stays_clear(self):
        report = self.jump()
        self.assertEqual(checks["check_jump"](report, "halo3"), 1)
        report["ticks"][-1]["store"]["h3"].update(mode="airborne", grounded=False)
        with self.assertRaisesRegex(ValueError, "launch and landing"):
            checks["check_jump"](report, "halo3")

    def test_no_jump_for_a_walk_off_or_a_non_biped_mode(self):
        for change in (dict(since_jump=127), dict(mode="ground", grounded=True),
                       dict(mode="vehicle"), dict(mode="dead"), dict(grounded=True)):
            report = self.jump()
            for row in report["ticks"][6:52]:
                row["store"]["h3"].update(change)
                row["airborne"] = True
            with self.subTest(change=change), self.assertRaisesRegex(ValueError, "launch and landing"):
                checks["check_jump"](report, "halo3")

    def test_older_models_keep_guest_landing_check(self):
        for model in ("halo1", "halo2"):
            report = self.jump()
            report["model"] = model
            for row in report["ticks"]:
                del row["store"]
            self.assertEqual(checks["check_jump"](report, model), 1)
            report["ticks"][-1]["airborne"] = True
            with self.assertRaisesRegex(ValueError, "standing jump"):
                checks["check_jump"](report, model)

    def test_showcase_checks_the_jump_after_walking(self):
        driver = runpy.run_path(str(Path(__file__).resolve().parents[1] / "h3-showcase.py"))
        move = driver["move_step"]
        report = self.jump()
        report["ticks"][:0] = [report["initial"]] * 45
        report["initial"] = dict(position=[-2, 0, 0])
        record = Mock()
        with patch.dict(move.__globals__, run_probe=lambda *a: (report, None, []),
                        save=Mock(), record=record):
            move()
            self.assertTrue(record.call_args.args[1]["jumped"])
            report["ticks"][-1]["store"]["h3"].clear()
            move()
            self.assertFalse(record.call_args.args[1]["jumped"])
            report["model"] = "vehicle"
            report["ticks"][52]["airborne"] = True
            move()
            self.assertFalse(record.call_args.args[1]["jumped"])


class LastResortGate(unittest.TestCase):
    def setUp(self):
        self.calls = []
        self.switch = dict(kind="control", tag_name=checks["GATE_CONTROL"], id="control.e1ab00c2",
                           pos=[0.897056, -23.7826, 5.35911])
        self.offer = dict(kind=3, object="0xe1ab00c2")
        self.selected = self.offer
        self.settled = None
        self.pad_open = True
        self.timeout = False
        self.eyes = [0.897056, -23.2326, 5.73]

        def machine(i, name, value):
            return dict(kind="machine", id=f"machine.e1ab00c{i}", position=value,
                        tag_name=f"{checks['GATE_TAGS']}\\{name}\\{name}", pos=checks["GATE_MACHINES"][name])

        self.before = [machine(0, "house_gate", 0), machine(1, "zan_barricade", 0)]
        self.after = [machine(1, "zan_barricade", 1), machine(0, "house_gate", 1)]
        self.wheel = dict(kind="machine", id="machine.e1ab00c4", tag_name=checks["GATE_TAGS"] + r"\big_wheel\big_wheel",
                          placement=0, position=0.75,
                          device=dict(animated=True, power=1, pose_dirty=False, node_forward=[0, 0, 1]))
        self.rotated = dict(self.wheel, position=0.25, device=dict(self.wheel["device"], node_forward=[0, 0, -1]))
        self.ticks = 375

    def call(self, method, **params):
        self.calls.append((method, params))
        pressed = any(name == "input.pad" for name, _ in self.calls)
        if method == "world.query":
            if params["kind"] == ["control"]:
                return dict(objects=[self.switch], total=1)
            wheel = self.rotated if pressed else self.wheel
            return dict(objects=[wheel, *(self.after if pressed else self.before)], total=3,
                        at=dict(activation=1, map_ticks=100 + (self.ticks if pressed else 0)))
        if method == "render.capture":
            return dict(path="switch.png")
        if method == "sim.interaction":
            return dict(eye=self.eyes, unit="0xe1000021", record=self.settled if pressed else self.selected)
        if method == "sim.state.set":
            self.assertEqual(params["player"], "player.0")
            self.assertLessEqual(set(params), {"player", "pos", "exact", "facing"})
        elif method == "input.pad":
            self.assertEqual(params, dict(player=0, steps=[dict(buttons=["x"], ticks=45)]))
            return dict(open=self.pad_open)
        elif method == "session.wait" and pressed and self.timeout:
            raise RuntimeError("timeout")
        else:
            self.assertIn(method, ("session.wait", "input.release", "probe.move"))

    def exercise(self, captures=None):
        checks["last_resort_gate"](self.call, "halo1:halo3/zanzibar", captures)

    def test_aim_at_the_panel_and_press_x_for_both_live_machines(self):
        self.exercise()
        self.assertEqual([m for m, p in self.calls if m.startswith("input.")], ["input.pad", "input.release"])
        aim, = [p["facing"] for m, p in self.calls if m == "sim.state.set" and "facing" in p]
        self.assertAlmostEqual(aim[0], 0)
        self.assertLess(aim[1], 0)
        self.assertAlmostEqual(aim[2] / aim[1], (5.60911 - self.eyes[2]) / -0.55)
        self.assertTrue(any(p.get("until") == {"ticks": 180} for m, p in self.calls))

    def test_refuse_wrong_handle_kind_and_preopened_gate_before_input(self):
        for record in (None, dict(kind=3, object="0xe1ab00c3"), dict(self.offer, kind=1)):
            self.selected = record
            with self.subTest(record=record), self.assertRaisesRegex(ValueError, "did not select"):
                self.exercise()
        self.selected = self.offer
        self.before[1]["position"] = 1
        with self.assertRaisesRegex(ValueError, "zan_barricade travel"):
            self.exercise()
        self.assertFalse(any(m == "input.pad" for m, _ in self.calls))

    def test_require_both_endpoints_and_the_same_salted_handles(self):
        for i, change in [(0, dict(position=0.8)), (1, dict(position=None)), (1, dict(position=float("nan"))),
                          (1, dict(id="machine.e1ac00c0")), (1, dict(tag_name="other"))]:
            with self.subTest(change=change), patch.dict(self.after[i], change), self.assertRaises(ValueError):
                self.calls.clear()
                self.exercise()
        self.calls.clear()
        self.settled = self.offer
        with self.assertRaisesRegex(ValueError, "one-use"):
            self.exercise()

    def test_wheel_needs_a_live_gear_and_a_matching_node_even_across_wrap(self):
        self.exercise()
        for change in [dict(position=self.wheel["position"], device=self.wheel["device"]),
                       dict(id="machine.e1ac00c4"), dict(placement=1), dict(position=None),
                       dict(device=None), dict(device=self.wheel["device"])]:
            with self.subTest(change=change), patch.dict(self.rotated, change), self.assertRaisesRegex(ValueError, "big_wheel"):
                self.calls.clear()
                self.exercise()
        for change in [dict(power=0), dict(animated=False), dict(pose_dirty=True),
                       dict(node_forward=[1, float("nan"), 0]), dict(node_forward=None)]:
            with self.subTest(change=change), patch.dict(self.rotated["device"], change), self.assertRaisesRegex(ValueError, "big_wheel"):
                self.calls.clear()
                self.exercise()
        self.ticks = 240
        self.calls.clear()
        with self.assertRaisesRegex(ValueError, "big_wheel travel"):
            self.exercise()

    def test_release_pad_and_keep_evidence_when_input_fails(self):
        import json
        import tempfile
        for self.pad_open, self.timeout, error in [(False, False, ValueError), (True, True, RuntimeError)]:
            self.calls.clear()
            with tempfile.TemporaryDirectory() as tmp, patch("shutil.copyfile"):
                with self.assertRaises(error):
                    self.exercise(Path(tmp))
                self.assertEqual(self.calls[-1], ("input.release", {"player": 0}))
                row = json.loads((Path(tmp) / "halo1-last-resort-gate.json").read_text())
                self.assertEqual(row["selected"]["record"], self.offer)


class CampaignCheckpoint(unittest.TestCase):
    def test_crater_revert_requires_stamp_position_and_objectives(self):
        def row(x, objective, stamp):
            return dict(player=dict(pos=[x, 0, 0]), objectives=dict(g_cc_obj_control=objective),
                        checkpoint=dict(at=dict(activation=3, map="010_jungle"), slot=1,
                                        last_save_tick=257, reverted_tick=stamp,
                                        revert_requested=False, revert_refused=False))

        saved, moved = row(0, 1, -1), row(9, 2, -1)
        call = Mock()
        restore = checks["crater_revert"]
        restored = row(0.2, 1, 258)
        self.assertIs(restore(call, saved, moved, lambda _: restored), restored)
        call.assert_any_call("campaign.revert", activation=3, slot=1, last_save_tick=257)
        refused = row(0, 1, 258)
        refused["checkpoint"]["revert_refused"] = True
        for bad in [row(0, 1, -1), row(9, 1, 258), row(0, 2, 258), refused]:
            with self.assertRaisesRegex(ValueError, "did not restore"):
                restore(call, saved, moved, lambda _: bad)

    def test_crows_nest_needs_a_live_section_change_and_fresh_save(self):
        def exercise(activate=True, write=True, skip=False, problem=None):
            stage = 0
            walked = crossed = settled = False
            hangar = "020_04_hangar_a"
            attack = "020_04_covenant_phantom_attack"
            hangar_end = [-34.23, 0.77, -6.8]
            end = [-25.0, 19.04, -4.8]
            points = [[-31.074, 45.880, -4.85], [-25.484, 43.294, -7.35],
                      [-25.0, 20.68, -4.65], [-46.792, 24.269, -6.65],
                      [-34.23, -0.58, -6.65], [-25.862, 3.999, -6.65],
                      [-21.082, 3.998, -6.65], [-13.239, 1.285, -8.65], [-7.917, 6.048, -9.65]]
            names = ("command_center_intro_marines", "cave_a_start_trig", "cave_a_marine_1", "highway_a_start_trig",
                     "hangar_a_start_trig", "hangar_a_entrance_trig", "hangar_a_door_entrance_trig",
                     "hangar_a_var02", "hangar_a_var03")

            def call(method, **args):
                nonlocal stage, walked, crossed, settled
                if method == "campaign.route":
                    return dict(route=[dict(trigger=name, index=i, centre=[0, 0, 0])
                                       for i, name in zip((82, 8, 39, 7, 2, 145, 3, 95, 142), names)
                                       if i != 39 or problem != "wait"],
                                switches=[{"volume": v, "from": src, "to": src + 1, "centre": [3, 0, 0]}
                                          for v, src in ((153, 0), (155, 1), (207, 1))
                                          if problem != "alternate" or v != 207])
                if method == "collision.trace":
                    self.assertEqual(args["delta"], [0, 0, -1])
                    self.assertIn(args["flags"], (1, 5))
                    bad = problem == "floor" and args["flags"] == 5 and stage == 1
                    if crossed and stage == 5 and problem == "hangar_floor":
                        bad = True
                    if walked and stage == 3 and problem == "terrain":
                        bad = True
                    return dict(hit_type=1, fraction=0.25 if bad else 0.65)
                if method == "sim.state.set":
                    if "facing" in args:
                        self.assertIn(stage, (3, 5))
                        self.assertEqual(args, dict(player="player.0", facing=[0, 1 if stage == 5 else -1, 0]))
                        return {}
                    self.assertEqual(args, dict(player="player.0", pos=points[stage]))
                    if (stage, problem) in ((2, "refused"), (4, "hangar_refused")):
                        raise RuntimeError("PLAYER_PLACE_NEAR refused")
                    if stage == 3:
                        self.assertTrue(walked)
                    stage += 1
                elif method == "probe.move":
                    if stage == 5:
                        self.assertTrue(walked)
                        self.assertFalse(crossed)
                        self.assertEqual(args, dict(player=0, ticks=55, steps=[
                            dict(ticks=5), dict(left=[0, 1], ticks=20), dict(ticks=30)]))
                        crossed = True
                        return dict(model="halo3", initial=dict(position=[*points[4][:2], -6.8]),
                                    ticks=[dict(position=hangar_end)] * 55)
                    self.assertEqual(stage, 3)
                    self.assertFalse(walked)
                    self.assertEqual(args, dict(player=0, ticks=59, steps=[
                        dict(ticks=5), dict(left=[0, 1], ticks=24), dict(ticks=30)]))
                    walked = True
                    return dict(model="halo1" if problem == "model" else "halo3",
                                initial=dict(position=[*points[2][:2], -4.8]),
                                ticks=[dict(position=end)] * 59)
                elif method == "session.wait":
                    if stage == 6 and args["until"]["ticks"] == 215:
                        settled = True
                    return {}
                elif method == "sim.view":
                    p = points[max(stage - 1, 0)]
                    player = dict(health=1, unit=17, physics=dict(airborne=problem == "airborne"),
                                  pos=[*p[:2], p[2] - 0.15] if problem != "miss" else [0, 0, 0])
                    if walked and stage == 3:
                        player.update(pos=end, unit=18 if problem == "unit" else 17)
                    if crossed and stage == 5:
                        player.update(pos=hangar_end, unit=18 if problem == "hangar_unit" else 17)
                    return dict(at=dict(tick=100), player={"0": player})
                elif method == "hs.globals":
                    control = 10 if stage < 2 else 40 if crossed else 30 if skip or stage >= 4 else 20
                    pos = 3 if problem == "position" and stage == 8 else max(0, stage - 6)
                    values = dict(base_obj_control=control, var_hangar_a_pos=pos, g_insertion_index=1)
                    if problem in ("linked", "pilots", "command"):
                        values.update(phantom_ready=0, hangar_a_perf_hack=0)
                    return dict(globals=[dict(name=k, value=dict(number=v)) for k, v in values.items()])
                elif method == "hs.calls":
                    if args["builtin"] == "volume_teleport_players_not_inside":
                        return dict(calls=[dict(seq=7 if problem == "order" else 5, script=hangar)])
                    if args["builtin"] == "device_set_position_immediate":
                        return dict(calls=[dict(seq=6, script=hangar)])
                    if args["builtin"] == "ai_place":
                        return dict(calls=[dict(script=hangar)] * 5
                                    + [dict(script=attack)] * (1 if problem == "pilots" else 2))
                    if args["builtin"] == "cs_run_command_script":
                        count = 3 if stage >= 7 and problem != "command" else 2
                        return dict(calls=[dict(script=attack)] * count)
                    if args["builtin"] in ("vehicle_load_magic", "vehicle_unload"):
                        return dict(calls=[])
                    if args["builtin"] == "objectives_show_up_to":
                        script = "other" if problem == "objective" else "obj_init_set"
                        return dict(calls=[dict(seq=8, script=script)] if stage else [])
                    calls = [dict(seq=i) for i in range((1, 2, 3, 3, 4)[min(stage, 4)])]
                    if stage >= 6 or (problem == "early_save" and crossed):
                        calls.append(dict(seq=4, script="other" if problem == "script" else hangar))
                    if problem == "replay" and stage == 7:
                        calls.append(dict(seq=7, script=hangar))
                    return dict(calls=calls)
                elif method == "campaign.checkpoint":
                    slot = int(write and stage >= (3 if problem == "delayed" else 2))
                    if stage >= 6 and settled and problem != "stale":
                        slot = 0
                    return dict(slot=slot, valid=[True, True], saving=False, save_level=0,
                                revert_requested=False, reverted_tick=57 if stage and problem == "rollback" else -1)
                elif method == "sim.bsps":
                    active = int(activate and (walked or stage == 3 and problem == "early"))
                    active += int(crossed)
                    return dict(active=active, loaded=0 if problem == "loaded" else 1 if problem == "hangar_loaded" and crossed else active)
                elif method == "render.capture":
                    return dict(path="capture.png")
                elif method == "hs.faults":
                    return dict(faults=[])
                else:
                    self.fail(method)

            with patch.object(Path, "write_text"), patch("builtins.print"), patch("shutil.copyfile") as copied:
                checks["crows_nest_route"](call, "halo3:halo3/020_base", Path("."))
                copied.assert_called_once_with("capture.png", Path("halo3-hangar-a.png"))
            self.assertEqual(stage, 9)
            self.assertTrue(crossed and settled)

        exercise()
        exercise(problem="delayed")
        exercise(problem="linked")
        for problem, message in (("floor", "expected floor"), ("airborne", "did not land"),
                                 ("miss", "did not land"), ("rollback", "reverted"),
                                 ("objective", "missing objective"), ("wait", "cave_a_marine_1"),
                                 ("early", "unstable Cave A"), ("loaded", "did not activate"),
                                 ("terrain", "expected floor"), ("unit", "crossing switch"),
                                 ("model", "crossing switch"), ("alternate", "activation box 207"),
                                 ("hangar_floor", "expected floor"), ("hangar_loaded", "did not activate"),
                                 ("hangar_unit", "switch 155"), ("position", "position 2"),
                                 ("early_save", "before crossing"), ("order", "regroup"),
                                 ("script", "entrance save"), ("stale", "entrance checkpoint"),
                                 ("replay", "replayed"), ("pilots", "attack dispatch"),
                                 ("command", "attack dispatch")):
            with self.subTest(problem=problem), self.assertRaisesRegex(ValueError, message):
                exercise(problem=problem)
        with self.assertRaisesRegex(RuntimeError, "PLAYER_PLACE_NEAR refused"):
            exercise(problem="refused")
        with self.assertRaisesRegex(RuntimeError, "PLAYER_PLACE_NEAR refused"):
            exercise(problem="hangar_refused")
        with self.assertRaisesRegex(ValueError, "did not activate"):
            exercise(activate=False)
        with self.assertRaisesRegex(ValueError, "checkpoint"):
            exercise(write=False)
        with self.assertRaisesRegex(ValueError, "Cave A"):
            exercise(skip=True)

    def test_warehouse_requires_automatic_changes_and_a_distinct_written_save(self):
        def exercise(load=True, save=True, doors=True, stall=7, requests=8,
                     lake_load=True, lake_save=True, lake_doors=True, lake_requests=7,
                     lake_stall=10, overlap=True, wrong_position=False,
                     factory_stall=7, factory_save=True, lake_a_stall=9, late_save=True,
                     ship_load=True, ship_ranges=True, ship_save=True, ship_door=True, ship_wake=True,
                     ship_complete=True, ship_early=False, missing_floor=None, problem=None):
            stage = 1  # Workertown has already walked switch 4.
            walked = 0
            position = [0, 0, 0]
            approaches = {
                13: ([-66.24, 28.65, 0.15], [-66.24, 31.35, 0.15]),
                19: ([-49.8, 33.5, -1.35], [-47.1, 33.5, -1.35]),
                34: ([30.7, -9.2, -1.35], [30.7, -11.9, -1.4]),
                41: ([-3.05, -19.5, -1.4], [-5.75, -19.5, -1.4]),
                51: ([1.84, -71.0, -4.682], [4.54, -71.0, -4.361]),
            }
            targets = [end for _, end in approaches.values()]
            # Only these points have ground. A placement at the mock box
            # centre instead of checking its landing must fail the fixture.
            landings = {
                **{n: start for n, (start, _) in approaches.items()},
                2: [-66.933, -17.242, 0.15], 14: [-66.4, 33.55, 0.15],
                15: [-62.48, 36.99, -1.35], 25: [-43.76, 17.314, -1.35],
                26: [-38.058, 12.836, -1.35], 36: [26.375, -15.966, -1.38],
                37: [31.521, -15.102, -1.35], 39: [10.7, -19.2, -0.35],
                46: [-7.922, -40.606, -2.706],
                47: [-7.922, -40.606, -2.706], 54: [20.208, -79.961, 0.034],
            }
            checked = None

            def call(method, **args):
                nonlocal stage, checked, walked, position
                active = 1 + walked + int(stage >= 56 and ship_complete)
                if ship_early and stage == 51:
                    active = 6
                if method == "campaign.route":
                    waits = [(f"tv_wh_{n:02}", n + 2) for n in range(1, 13)]
                    waits += [("tv_wh_13a", 15), ("tv_wh_13b", 15), ("tv_enc_warehouse", 2)]
                    waits += [(f"tv_ta_{n:02}", n + 15) for n in range(1, 8)]
                    waits += [("tv_enc_lakebed_b", 24)]
                    waits += [(f"tv_lb_{n:02}", n + 24) for n in range(1, 11)]
                    waits += [("tv_enc_factory_arm_b", 36)] + [(f"tv_fb_{n:02}", 36+n) for n in range(1,8)]
                    waits += [(f"tv_enc_lakebed_a_0{n}", 45) for n in (1,2)]
                    waits += [(f"tv_la_01{suffix}", 46) for suffix in "abc"]
                    waits += [(f"tv_la_{n:02}", 45+n) for n in range(2,10)]
                    waits.append(("tv_enc_floodship", 56))
                    return dict(route=[dict(trigger=name, centre=[pos, 0, 0]) for name, pos in waits],
                                switches=[dict(volume=i, centre=[[1, 14, 23, 35, 44][j], 0, 0],
                                               **{"from": j, "to": j + 1})
                                          for i in range(3, 18) for j in [min(4, (i-3)//2)]] + [
                                    {"volume": 18, "centre": [55, 0, 0], "from": 5, "to": 6},
                                    {"volume": 121, "centre": None, "from": 7, "to": 6, "clusters": [0, 3]},
                                    {"volume": 122, "centre": None, "from": 6, "to": 7,
                                     "clusters": [3, 5] if ship_ranges else [0, 3]}])
                if method == "collision.trace":
                    if args["start"] in targets:
                        self.assertEqual(args["flags"], 5)
                        changed = problem == "floor" and walked == 1
                        return dict(hit_type=1, fraction=0.55 if changed else 0.375)
                    checked = next(i for i, pos in landings.items() if pos == args["start"] and i > stage)
                    self.assertEqual(args["delta"], [0, 0, -0.4])
                    self.assertEqual(args["flags"], 5 if checked in approaches else 1)
                    return dict(hit_type=int(checked != missing_floor), fraction=0.375)
                if method == "probe.move":
                    self.assertEqual(stage, list(approaches)[walked])
                    self.assertEqual(args["steps"][1]["left"], [0, 1])
                    start = position
                    landing = targets[walked]
                    walked += 1
                    if overlap:
                        stage = {34: 37, 41: 43, 51: 52}.get(stage, stage)
                    position = [*landing[:2], landing[2] - 0.15]
                    return dict(model="halo1" if problem == "model" else "halo3",
                                initial=dict(position=start),
                                ticks=[dict(position=position)] * args["ticks"])
                if method == "sim.state.set":
                    if "facing" in args:
                        self.assertNotIn("pos", args)
                        return {}
                    self.assertNotIn(args["pos"], targets)
                    position = [*args["pos"][:2], args["pos"][2] - 0.15]
                    if checked is not None:
                        if checked == 13 and problem == "refused":
                            raise RuntimeError("PLAYER_PLACE_NEAR refused")
                        self.assertEqual(args["pos"], landings[checked])
                        stage, checked = checked, None
                    elif args["pos"] == [22.6468, -81.2, -4.10]:
                        self.assertEqual(active, 6)
                        stage = 56
                    else:
                        stage = args["pos"][0]
                        self.assertNotIn(stage, landings)
                elif method == "session.wait":
                    return {}
                elif method == "sim.view":
                    respawn = walked and problem == "unit"
                    return dict(at={}, player={"0": dict(health=1, pos=position,
                                unit="other" if respawn else "live",
                                physics={"airborne": bool(walked and problem == "airborne")})})
                elif method == "hs.globals":
                    wh = min(13, max(0, stage - 2))
                    return dict(globals=[
                        dict(name="g_fs_obj_control", value=dict(number=int(stage >= 56 and ship_wake))),
                        dict(name="g_wh_obj_control", value=dict(number=11 if wh == 10 else wh)),
                        dict(name="g_ta_obj_control", value=dict(number=min(stall, max(0, stage - 15)))),
                        dict(name="g_fb_obj_control", value=dict(number=min(factory_stall, max(0, stage - 36)))),
                        dict(name="g_la_obj_control", value=dict(number=min(lake_a_stall, max(0, stage - 45)))),
                        dict(name="g_lb_obj_control", value=dict(number=min(lake_stall, max(0, stage - 24)))),
                    ])
                elif method == "hs.calls":
                    if args["builtin"] == "game_save":
                        saves = [dict(seq=n, script="enc_warehouse") for n in (1, 3, 5, 7, 9, 11, 12, 13)[:requests] if n + 2 <= stage]
                        entry = 21 if overlap else 24
                        saves += [dict(seq=n + 40, script="enc_lakebed_b")
                                  for n in (0, 1, 3, 5, 7, 9, 10)[:lake_requests]
                                  if stage >= (entry if n == 0 else n + 24)]
                        saves += [dict(seq=60+n, script="enc_factory_arm_b") for n in range(1,8) if stage >= 36+n]
                        if stage >= 47:
                            saves.append(dict(seq=70, script="sc_la_mid_save01"))
                        if stage >= 51 and late_save:
                            saves.append(dict(seq=71, script="sc_la_mid_save02"))
                        if stage >= 56:
                            saves.append(dict(seq=72, script="enc_floodship"))
                        return dict(calls=saves)
                    positions = [0.75, 0.75, 0.75, 0, 0, 0, 1, 0, 0, 1, 0 if wrong_position else 0.85, 0]
                    positions += [0, 0.85, 0, 0, 0.65, 0 if ship_door else 1]
                    count = [0, 4, 7 if doors else 4, 12 if lake_doors else 9, 15, 17, 18, 18][active]
                    return dict(calls=[dict(seq=i, script="gs_lock_doors", args=["0x1234", str(positions[i])])
                                       for i in range(7 if active == 3 else 0, count)])
                elif method == "campaign.checkpoint":
                    slot = int(save and stage >= 3 and not (lake_save and stage >= (21 if overlap else 24)))
                    if stage >= 37 and factory_save:
                        slot = 1
                    if stage >= 56 and ship_save:
                        slot = 0
                    return dict(slot=slot, valid=[True, True], saving=False, save_level=0)
                elif method == "sim.bsps":
                    loaded = active if load and (active != 3 or lake_load) else 0
                    return dict(count=8, active=active, loaded=0 if active == 6 and not ship_load else loaded)
                elif method == "hs.faults":
                    return dict(faults=[])
                else:
                    self.fail(method)

            with patch.object(Path, "write_text"), patch("builtins.print"):
                checks["warehouse_route"](call, "halo3:halo3/050_floodvoi", Path("."))
            self.assertEqual(stage, 56)
            self.assertEqual(walked, 5)

        exercise()
        exercise(overlap=False)
        for problem, expected in (("floor", "wrong after floor"), ("model", "wrong movement model"),
                                  ("unit", "lost player"), ("airborne", "lost player")):
            with self.subTest(problem=problem), self.assertRaisesRegex(ValueError, expected):
                exercise(problem=problem)
        with self.assertRaisesRegex(RuntimeError, "PLAYER_PLACE_NEAR refused"):
            exercise(problem="refused")
        with self.assertRaisesRegex(ValueError, "tv_enc_factory_arm_b: missing retained collision floor"):
            exercise(missing_floor=36, overlap=False)
        with self.assertRaisesRegex(ValueError, "automatic change 5 to 6"):
            exercise(ship_load=False, overlap=False)
        with self.assertRaisesRegex(ValueError, "complete ship"):
            exercise(ship_complete=False)
        with self.assertRaisesRegex(ValueError, "Lakebed A lost"):
            exercise(ship_early=True)
        with self.assertRaisesRegex(ValueError, "Floodship cluster switches"):
            exercise(ship_ranges=False)
        with self.assertRaisesRegex(ValueError, "Floodship checkpoint"):
            exercise(ship_save=False)
        with self.assertRaisesRegex(ValueError, "Floodship door"):
            exercise(ship_door=False)
        with self.assertRaisesRegex(ValueError, "tv_enc_floodship"):
            exercise(ship_wake=False)
        with self.assertRaisesRegex(ValueError, "destination structure"):
            exercise(lake_load=False)
        with self.assertRaisesRegex(ValueError, "Lakebed B checkpoint"):
            exercise(lake_save=False)
        with self.assertRaisesRegex(ValueError, "Lakebed B door"):
            exercise(lake_doors=False)
        with self.assertRaisesRegex(ValueError, "invalid operands"):
            exercise(wrong_position=True)
        with self.assertRaisesRegex(ValueError, "seven Lakebed B"):
            exercise(lake_requests=6)
        with self.assertRaisesRegex(ValueError, "tv_lb_10"):
            exercise(lake_stall=9)
        with self.assertRaisesRegex(ValueError, "tv_fb_07"):
            exercise(factory_stall=6)
        with self.assertRaisesRegex(ValueError, "Factory Arm B checkpoint"):
            exercise(factory_save=False)
        with self.assertRaisesRegex(ValueError, "tv_la_09"):
            exercise(lake_a_stall=8)
        with self.assertRaisesRegex(ValueError, "sc_la_mid_save02"):
            exercise(late_save=False)
        with self.assertRaisesRegex(ValueError, "automatic change"):
            exercise(load=False)
        with self.assertRaisesRegex(ValueError, "checkpoint"):
            exercise(save=False)
        with self.assertRaisesRegex(ValueError, "retirement door"):
            exercise(doors=False)
        with self.assertRaisesRegex(ValueError, "tv_ta_05"):
            exercise(stall=4)
        with self.assertRaisesRegex(ValueError, "eight Warehouse"):
            exercise(requests=7)

    def test_path_and_substation_require_controls_and_live_waves(self):
        def run(prefix, slot, gates, *, dead=False, wrong=False):
            positions = iter(gates)
            seen = []
            def crossing(label, pos, targets):
                self.assertEqual(targets, {slot: (slot,)})
                control, centre = next(positions)
                self.assertEqual(centre, pos)
                row = dict(label=label)
                seen.append(control)
                return row, lambda: None
            def call(method, **params):
                if method == "hs.globals":
                    value = -1 if wrong else seen[-1]
                    return dict(globals=[dict(name=f"g_{prefix}_obj_control", value=dict(number=value))])
                if method == "hs.calls":
                    return dict(calls=[])
                if method == "campaign.checkpoint":
                    return {}
                if method == "sim.ai.squads":
                    return dict(squads=[dict(name=f"sq_{prefix}_cov_01_ft1", actors=int(not dead)),
                                        dict(name=f"sq_{prefix}_cov_010", actors=4)])
                self.fail(method)
            checks["sierra_encounter"](call, crossing, prefix, slot, gates,
                                        {0: (f"sq_{prefix}_cov_01",)})
            return seen

        self.assertEqual(run("pa", 4, checks["PATH_A"]), list(range(10)))
        self.assertEqual(run("ss", 5, checks["SUBSTATION"]), [0, 1, 2, 3, 4, 5, 6, 8, 10])
        with self.assertRaisesRegex(ValueError, "no living actors"):
            run("pa", 4, checks["PATH_A"], dead=True)
        with self.assertRaisesRegex(ValueError, "expected g_ss_obj_control"):
            run("ss", 5, checks["SUBSTATION"], wrong=True)

    def test_grunt_camp_checks_both_branches_and_living_squads(self):
        def run(alt, missing=False, wrong=False):
            history = []
            values = iter([0, 0, 1, 3 if alt else 2, 0 if wrong else (5 if alt else 4), 6, 7])

            def crossing(label, pos, targets):
                self.assertEqual(targets, {3: (3,)})
                entry = {"label": label}
                return entry, lambda: history.append(entry.copy())

            def call(method, **kw):
                if method == "hs.globals":
                    return dict(globals=[dict(name="g_gc_obj_control", value=dict(number=next(values)))])
                if method == "hs.calls":
                    return dict(calls=[])
                if method == "campaign.checkpoint":
                    return {}
                if method == "sim.ai.squads":
                    return dict(squads=[dict(name=f"sq_gc_grunt_0{i}", actors=1) for i in range(1, 3 if missing else 4)])
                self.fail(method)

            checks["grunt_camp"](call, crossing, alt)
            return [e["label"] for e in history]

        self.assertEqual(run(False)[-4:], ["tv_gc_02", "tv_gc_04", "tv_gc_06a", "tv_gc_07a"])
        self.assertEqual(run(True)[-4:], ["tv_gc_03", "tv_gc_05", "tv_gc_06c", "tv_gc_07b"])
        with self.assertRaisesRegex(ValueError, "no living actors"):
            run(False, missing=True)
        with self.assertRaisesRegex(ValueError, "unexpected camp objective"):
            run(True, wrong=True)

    def test_path_b_requires_both_pools_and_excludes_the_substation_sniper(self):
        actors = dict(sq_pb_jackal_01=1, sq_pb_jackal_07_heroic=1, sq_pb_jackal_13=1)
        check = checks["check_path_b_pools"]
        check(dict(actors=actors))
        for key in ("sq_pb_jackal_07_heroic", "sq_pb_jackal_13"):
            with self.assertRaisesRegex(ValueError, "no living Jackals"):
                check(dict(actors={**actors, key: 0}))

    def test_sierra_both_dam_approaches_require_real_changes(self):
        from tempfile import TemporaryDirectory
        switches = [dict(volume=v, **{"from": i, "to": i + 1})
                    for i, volumes in enumerate(((2,), (4,), (7,), (11,), (13,), (17,), (19, 162), (21, 22)))
                    for v in volumes]

        def run(root, alternate=False, stalled=False):
            placed = []

            def call(method, **kw):
                if method == "campaign.route":
                    return dict(switches=switches)
                if method == "sim.bsps":
                    slot = 0 if stalled else len(placed)
                    return dict(count=9, active=slot, loaded=slot)
                if method == "sim.state.set":
                    self.assertEqual(set(kw), {"player", "pos"})
                    placed.append(kw["pos"])
                    return {}
                if method == "collision.trace":
                    return dict(hit_type=1, fraction=0.65)
                if method == "sim.view":
                    x, y, z = placed[-1]
                    return dict(player={"0": dict(health=1, physics=dict(airborne=False), pos=[x, y, z - 0.15])})
                if method == "session.wait":
                    return {}
                if method == "hs.faults":
                    return dict(faults=[])
                if method == "render.capture":
                    return dict(path=str(root / "frame.png"))
                self.fail(method)

            checks["sierra_dam"](call, "halo1:halo3/010_jungle", root, alternate)
            self.assertEqual(len(placed), 8)
            return placed

        with TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "frame.png").touch()
            main, alt = run(root), run(root, alternate=True)
            self.assertEqual(main[:6], alt[:6])
            self.assertTrue(all(a != b for a, b in zip(main[6:], alt[6:])))
            with self.assertRaisesRegex(ValueError, "destination partition"):
                run(root, stalled=True)
            switches.pop()
            with self.assertRaisesRegex(ValueError, "unexpected Sierra switches"):
                run(root)

    def test_tsavo_checkpoint_ownership_and_retained_highway_ground(self):
        import json
        from tempfile import TemporaryDirectory

        gates = [f"tv_elev_oc{i}" for i in range(1, 4)] + [f"tv_cav_oc{i}" for i in range(1, 9)]
        slots = [0] * 9 + [1, 1, 2, 3, 4, 5]

        def run(root, fault=None):
            placed = []
            walked = []
            stage = None
            walks = {9: checks["TSAVO_WALKS"]["tv_cav_oc7"], 12: checks["TSAVO_WALKS"]["cd"],
                     14: checks["TSAVO_WALKS"]["de"]}
            waited = []
            switches = []
            for v, origins, dest, span in [(0, [0], 1, [2, 8]), (1, [0], 1, [2, 8]),
                                           (2, [1, 2], 3, [6, 13]), (3, [1, 2], 3, [6, 13]),
                                           (4, [3, 4], 5, [7, 23])]:
                for origin in origins:
                    switches.append({"volume": v, "from": origin, "to": dest, "centre": [1, 2, 3],
                                     "clusters": span})
            for i, base in enumerate([1, 3, 5]):
                for k in (0, 1):
                    switches.append({"volume": 127 + i*2 + k, "from": base + 1 - k, "to": base + k,
                                     "centre": None, "clusters": [0, 6]})
            if fault == "transfer":
                switches[0]["clusters"] = None
            if fault == "pair":
                switches.pop()

            def call(method, **kw):
                nonlocal stage
                n = len(placed)
                if method == "campaign.route":
                    return dict(switches=switches, route=[dict(trigger=t) for t in gates
                                                         if fault != "wait" or t != gates[1]])
                if method == "sim.bsps":
                    active = slots[n-1] if n else 0
                    if stage == "landed" and fault != "no transfer":
                        active = slots[n]
                    if stage == "ready" and fault == "early":
                        active = slots[n]
                    if n == 12 and fault == "seam":
                        active = 1
                    return dict(count=7, active=active, loaded=active)
                if method == "sim.state.set":
                    self.assertEqual(kw["player"], "player.0")
                    if "facing" in kw:
                        self.assertEqual(set(kw), {"player", "facing"})
                        self.assertEqual(stage, "ready")
                        _, start, end, _ = walks[n]
                        _, _, z = kw["facing"]
                        self.assertEqual(z, 0)
                        self.assertGreater(sum((b - a) * v for a, b, v in zip(start, end, kw["facing"])), 1.2)
                        stage = "aimed"
                        return {}
                    self.assertEqual(set(kw), {"player", "pos"})
                    if n in walks:
                        if stage is None:
                            self.assertEqual(kw["pos"], walks[n][1])
                            if fault == "transport":
                                raise RuntimeError("sim.state.set: lost session")
                            if fault == "refused":
                                raise RuntimeError("sim.state.set: placement (PLAYER_PLACE_NEAR 0x14e970) refused: no room")
                            stage = "ready"
                            return {}
                        self.assertEqual(stage, "landed")
                        stage = None
                    placed.append(kw["pos"])
                    return {}
                if method == "probe.move":
                    self.assertEqual(stage, "aimed")
                    key, start, end, ticks = walks[n]
                    self.assertEqual(kw, dict(player=0, ticks=ticks+35,
                                              steps=[{"ticks": 5}, {"left": [0, 1], "ticks": ticks}, {"ticks": 30}]))
                    walked.append(key)
                    stage = "landed"
                    pos = start if fault == "stalled" else end
                    return dict(model="halo3" if fault == "movement" else "halo1", initial=dict(position=start),
                                ticks=[dict(position=pos)] * (kw["ticks"] - int(fault == "short")))
                if method == "session.wait":
                    waited.append(kw["until"]["ticks"])
                    return {}
                if method == "collision.trace":
                    self.assertEqual((kw["delta"], kw["flags"]), ([0, 0, -1], 1))
                    if n == 9 and fault == "bad floor" and kw["start"][0] == walks[n][1][0]:
                        return dict(hit_type=0, fraction=0)
                    contact = stage == "landed" and abs(kw["start"][2] - (walks[n][2][2] + 0.35)) < 0.01
                    fraction = 0.50 if contact else 0.65
                    if (n == 10 and fault == "height") or (stage == "landed" and fault == "leg floor"):
                        fraction += 0.1
                    return dict(hit_type=int(fault != "hole" or n != 14), fraction=fraction)
                if method == "sim.view":
                    x, y, z = walks[n][2 if stage == "landed" else 1] if stage else placed[-1]
                    p = dict(health=1, physics=dict(airborne=fault == "air"), pos=[x, y, z-0.15], unit="first")
                    if stage == "ready":
                        if fault == "dead":
                            p["health"] = 0
                        if fault == "lost unit":
                            return dict(player={})
                        if fault == "moved":
                            p["pos"][0] += 1
                    if stage == "landed" and fault == "new unit" or n == 10 and fault == "replaced after":
                        p["unit"] = "replacement"
                    return dict(player={"0": p})
                if method == "hs.faults":
                    bad = fault == "hs" or (stage == "landed" and fault == "bad script")
                    return dict(faults=["fault"] if bad else [])
                if method == "render.capture":
                    return dict(path=str(root / "frame.png"))
                if method == "hs.globals":
                    return dict(globals=[dict(name=k, value=dict(number=v)) for k, v in [
                        ("s_insertion_index", 1), ("s_elevator_obj_control", min(n, 3)),
                        ("s_cavern_obj_control", 0 if fault == "stuck" else max(0, n-3))]])
                if method == "hs.calls":
                    if kw["builtin"] == "device_set_power":
                        self.assertEqual(kw["script"], "sc_elevator_start")
                        self.assertIn(300, waited)
                        return dict(calls=[] if fault == "button" else [dict(seq=40)])
                    self.assertEqual(kw["builtin"], "game_save")
                    calls = [dict(seq=1, script="sc_elev_title1")]
                    if fault != "title":
                        calls.append(dict(seq=2, script="sc_elevator_start"))
                    for k in (4, 8):
                        if n >= k:
                            script = "sc_elev_title1" if fault == "owner" else "sc_cavern_start"
                            calls.append(dict(seq=4 if fault == "stale" else k, script=script))
                    return dict(calls=calls)
                if method == "campaign.checkpoint":
                    slot = int(4 <= n < 8 and fault != "unchanged")
                    return dict(saving=False, save_level=0, valid=[True, True], slot=slot)
                self.fail(method)

            checks["tsavo_route"](call, "halo1:halo3/030_outskirts", root)
            rows = json.loads((root / "halo1-tsavo-route.json").read_text())["samples"]
            self.assertEqual([r["end"] for r in rows], slots)
            self.assertEqual([r["label"] for r in rows[:11]], gates)
            self.assertEqual([r["sector"] for r in rows[9:]], [2104, 731, 1908, 2881, 1271, 67])
            self.assertEqual([r["pos"] for r in rows], placed)
            self.assertEqual(walked, [1388, 445, 1112])
            self.assertEqual([(r["walk"]["start"], r["walk"]["end"]) for r in rows if "walk" in r],
                             [(0, 1), (2, 3), (4, 5)])

        with TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "frame.png").touch()
            run(root)
            with self.assertRaisesRegex(RuntimeError, "PLAYER_PLACE_NEAR"):
                run(root, "refused")
            last = json.loads((root / "halo1-tsavo-route.json").read_text())["samples"][-1]
            self.assertEqual(last["refused"]["pos"], [170.927, -268.105, -27.096])
            for key in ("player", "bsp", "faults"):
                self.assertIn(key, last["refused"])
            for fault in ("dead", "lost unit", "moved", "early"):
                with self.subTest(fault=fault), self.assertRaisesRegex(ValueError, "unstable transfer approach"):
                    run(root, fault)
            for fault in ("new unit", "bad script", "no transfer", "movement"):
                with self.subTest(fault=fault), self.assertRaisesRegex(ValueError, "failed automatic walk"):
                    run(root, fault)
            for fault in ("stalled", "short"):
                with self.subTest(fault=fault), self.assertRaisesRegex(ValueError, "transfer walk missed"):
                    run(root, fault)
            with self.assertRaisesRegex(ValueError, "transfer floor changed"):
                run(root, "leg floor")
            with self.assertRaisesRegex(RuntimeError, "lost session"):
                run(root, "transport")
            with self.assertRaisesRegex(ValueError, "missing tsavo"):
                run(root, "bad floor")
            with self.assertRaisesRegex(ValueError, "failed to settle"):
                run(root, "replaced after")
            for fault, message in [("transfer", "switches"), ("pair", "switches"), ("wait", "script wait"),
                                   ("title", "elevator save"), ("button", "entrance"), ("stuck", "objective"),
                                   ("owner", "oc1: no new"), ("unchanged", "oc1: no new"), ("stale", "oc5: no new"),
                                   ("seam", "destination"), ("height", "floor changed"), ("hole", "missing tsavo"),
                                   ("air", "failed to settle"), ("hs", "failed to settle")]:
                with self.subTest(fault=fault), self.assertRaisesRegex(ValueError, message):
                    run(root, fault)

    def test_covenant_changes_preserve_collision_and_contact(self):
        from tempfile import TemporaryDirectory
        rows = [(1, 2, 4), (1, 3, 4), (170, 0, 2), (170, 1, 3), (213, 0, 2), (213, 1, 3), (171, 4, 5)]

        def run(root, *, height=0, airborne=False, beach=2, omit=False):
            slots = iter([0, 0, beach, beach, 3, 3, 4])
            floors = iter([0.65, 0.65 + height] + [0.65] * 4)
            placed = []

            def call(method, **kw):
                if method == "campaign.route":
                    return dict(switches=[{"volume": v, "from": a, "to": b}
                                          for v, a, b in rows[int(omit):]])
                if method == "sim.bsps":
                    slot = next(slots)
                    return dict(count=6, active=slot, loaded=slot)
                if method == "sim.state.set":
                    self.assertEqual(set(kw), {"player", "pos"})
                    placed.append(kw["pos"])
                    return {}
                if method == "collision.trace":
                    self.assertEqual(kw["flags"], 1)
                    return dict(hit_type=1, fraction=next(floors))
                if method == "sim.view":
                    x, y, z = placed[-1]
                    player = dict(health=1, physics=dict(airborne=airborne), pos=[x, y, z - 0.15])
                    return dict(player={"0": player})
                if method == "session.wait":
                    return {}
                if method == "hs.faults":
                    return dict(faults=[])
                if method == "render.capture":
                    return dict(path=str(root / "frame.png"))
                self.fail(method)

            checks["covenant_route"](call, "halo3:halo3/100_citadel", root)
            self.assertEqual(len(placed), 3)

        with TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "frame.png").touch()
            run(root)
            for options, why in ((dict(height=0.08), "floor changed"),
                                 (dict(airborne=True), "settle"),
                                 (dict(beach=3), "partition"),
                                 (dict(omit=True), "incomplete beach")):
                with self.subTest(options=options), self.assertRaisesRegex(ValueError, why):
                    run(root, **options)

    def test_floodgate_exit_requires_a_live_switch_press_and_the_ark(self):
        def exercise(selected=True, positive=True, won=True, level="070_waste", biped="halo1",
                     powered=False, pad=True, health=1, faults=False):
            pressed = released = False

            def call(method, **args):
                nonlocal pressed, released
                if method == "world.query":
                    self.assertEqual(args["kind"], ["control"])
                    self.assertEqual(args["tag"], "050_floodvoi_invisible_switch")
                    return dict(total=1, objects=[dict(id="control.e1230003", pos=[.311, -103.582, -14.689])])
                if method == "sim.state.set":
                    self.assertFalse(pressed)
                    self.assertEqual(args["player"], "player.0")
                    return {}
                if method == "session.wait":
                    if "map" in args["until"]:
                        self.assertTrue(released)
                        self.assertEqual(args["until"]["map"], "070_waste")
                        return dict(at=dict(mode="campaign", map=level))
                    return {}
                if method == "sim.interaction":
                    return dict(record=dict(kind=3, object="0xe1230003" if selected else "0xe1240003"))
                if method == "hs.calls":
                    self.assertEqual(args["script"], "050_floodvoi_mission_won")
                    if not pressed:
                        return dict(calls=[dict(result=dict(type="real", value=float(powered)))], next=55)
                    self.assertEqual(args["since"], 55)
                    calls = [dict(builtin="device_group_get", seq=55, result=dict(type="real", value=float(positive)))]
                    if won:
                        calls.append(dict(builtin="game_won", seq=67))
                    return dict(calls=calls)
                if method == "hs.faults":
                    return dict(faults=["fault"] if faults else [])
                if method == "input.pad":
                    self.assertEqual(args, dict(player=0, steps=[dict(buttons=["x"], ticks=45)]))
                    pressed = True
                    return dict(open=pad)
                if method == "input.release":
                    released = True
                    return {}
                if method == "render.capture":
                    return dict(path="switch.png")
                if method == "edit.tags":
                    if args["group"] == "scnr":
                        return dict(scenario=9, tags=[dict(tag=9, name=r"halo3\levels\solo\070_waste\070_waste")])
                    return dict(tags=[dict(tag=3, name=biped + r"\characters\player")])
                self.fail(method)

            ark = dict(player=dict(health=health, ammo=[1]), frame=dict(path="ark.png"), unit=dict(definition=3))
            exit_check = checks["floodgate_exit"]
            with patch.object(Path, "write_text"), patch("shutil.copyfile"), patch("builtins.print"), \
                    patch.dict(exit_check.__globals__, {"capture": Mock(return_value=ark)}):
                try:
                    exit_check(call, "halo1:halo3/050_floodvoi", Path("."))
                finally:
                    self.assertEqual(pressed, released)

        exercise()
        for args, error in [({"selected": False}, "cannot interact"), ({"powered": True}, "waiting at zero"),
                            ({"pad": False}, "no open pad"), ({"positive": False}, "game_won"),
                            ({"won": False}, "game_won"), ({"faults": True}, "game_won"),
                            ({"level": "110_hc"}, "expected halo3/070_waste"),
                            ({"health": 0}, "no live player"), ({"biped": "halo3"}, "expected halo1")]:
            with self.subTest(args=args), self.assertRaisesRegex(ValueError, error):
                exercise(**args)

    def test_workertown_requires_new_save_and_handles_the_second_wait(self):
        def exercise(write, saves, stall):
            gate = 0

            def call(method, **args):
                nonlocal gate
                if method == "campaign.route":
                    return {"route": [dict(trigger=f"tv_wt_{n:02}", centre=[n, 0, 0])
                                      for n in range(1, 15)],
                            "switches": [{"volume": 4, "from": 0, "to": 1}]}
                if method == "sim.state.set":
                    if "facing" in args:
                        self.assertEqual(gate, 9)
                        self.assertNotIn("pos", args)
                        return {}
                    gate = args["pos"][0]
                    self.assertNotEqual(gate, 10)
                elif method == "probe.move":
                    self.assertEqual(gate, 9)
                    gate = 10
                    return dict(initial=dict(position=[-97.331, 8.108, -0.5]),
                                ticks=[dict(position=[-89.9, 8.1, -0.5])] * args["ticks"])
                elif method == "sim.bsps":
                    return dict(active=int(gate >= 10), loaded=int(gate >= 10))
                elif method == "collision.trace":
                    return dict(hit_type=1, fraction=0.708)
                elif method == "hs.faults":
                    return dict(faults=[])
                elif method == "session.wait":
                    return {}
                elif method == "sim.view":
                    return dict(at={}, player={"0": dict(health=1, unit="first",
                                pos=[-89.9, 8.1, -0.5], physics=dict(airborne=False))})
                elif method == "hs.globals":
                    control = min(stall, 1 if gate == 2 else gate)
                    return dict(globals=[dict(name="g_wt_obj_control", value=dict(number=control))])
                elif method == "hs.calls":
                    return dict(calls=[dict(seq=i) for i in range(min(gate, saves))])
                elif method == "campaign.checkpoint":
                    return dict(slot=0, valid=[write and gate > 0, False], saving=False, save_level=0)
                else:
                    self.fail(method)

            with patch.object(Path, "write_text"), patch("builtins.print"):
                checks["workertown_route"](call, "halo1:halo3/050_floodvoi", Path("."))
            self.assertEqual(gate, 14)

        exercise(True, 5, 14)
        with self.assertRaisesRegex(ValueError, "no new Workertown checkpoint"):
            exercise(False, 5, 14)
        with self.assertRaisesRegex(ValueError, "missing Workertown save"):
            exercise(True, 4, 14)
        with self.assertRaisesRegex(ValueError, "tv_wt_09"):
            exercise(True, 5, 8)


    def test_jungle_support_tracks_the_floor_before_a_sector_is_cached(self):
        check_support = checks["check_jungle_support"]
        point = [1, 2, 3]
        contact = dict(key="20002aa3", flags="40000000", point=point, normal=[0, 0, 1])
        support = dict(contacts=[contact], normal=[0, 0, 1], copied=True, contact_point=point,
                       words=["00002aa3", "ffffffff", "ffffffff"])
        readings = {"actor.1": dict(pos=point, support=support)}
        self.assertEqual(check_support(readings), 1)
        for change in (dict(copied=False), dict(contact_point=[0, 0, 0]),
                       dict(words=["ffffffff"] * 3), dict(words=["00002aa3", "ffffffff", "00000001"])):
            with self.subTest(change=change), self.assertRaisesRegex(ValueError, "lost its floor"):
                check_support({"actor.1": dict(pos=point, support={**support, **change})})
        support["contacts"] = []
        with self.assertRaisesRegex(ValueError, "no unambiguous"):
            check_support(readings)

    def test_jungle_floor_survives_instance_traversal(self):
        for kind, distance, succeeds in [(1, 0.4, True), (3, 0.2, True), (0, 1, False), (3, 0.8, False)]:
            def trace(method, *, start, delta, flags):
                self.assertEqual((method, start, delta), ("collision.trace", [1, 2, 3], [0, 0, -2]))
                if flags == 1:
                    return dict(hit_type=1, fraction=0.4)
                self.assertEqual(flags, 5)
                return dict(hit_type=kind, fraction=distance)

            readings = {}
            with self.subTest(kind=kind, fraction=distance):
                if succeeds:
                    checks["check_jungle_floor"](trace, [1, 2, 3], readings)
                else:
                    with self.assertRaisesRegex(ValueError, "Jungle Walk 03"):
                        checks["check_jungle_floor"](trace, [1, 2, 3], readings)
                self.assertIn("with_instances", readings)

    def test_sierra_uses_live_actor_teams_and_directed_calls(self):
        check_teams = checks["check_sierra_teams"]
        calls = [dict(script="mission_jungle", args=[hex(0xffff0000 | a), hex(0xffff0000 | b)])
                 for a, b in [(3, 1), (1, 3), (2, 1), (1, 2), (3, 2), (2, 3)]]
        squads = [dict(index=5, name="sq_jw_u_cov_01_grunts", actors=1, team=0)]
        actors = [dict(squad=5, team=7)]
        check_teams(squads, actors, calls)
        with self.assertRaisesRegex(ValueError, "alliances"):
            check_teams(squads, actors, calls[:-1])
        for wrong in ([], [dict(squad=5, team=3)]):
            with self.assertRaisesRegex(ValueError, "expected team 7"):
                check_teams(squads, wrong, calls)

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
                     colours=[dict(name="steel", rgb=[83] * 3), dict(name="white", rgb=[253, 254, 255])],
                     pending=True, feature=True, profile=dict(name="private"))

        def read(method):
            self.assertEqual(method, "player.appearance")
            return reply

        colours = checks["arm_colours"](read)
        self.assertEqual(colours["setting"]["primary"], "steel")
        self.assertEqual(colours["live"]["primary"], "white")
        self.assertEqual(colours["primary_rgb"], [253, 254, 255])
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

    def test_arms_match_the_live_palette_even_if_the_held_model_is_white(self):
        frame = spawn()
        arms, held = (i["parts"][0] for i in frame["instances"])
        held["change_colours"] = [[1, 1, 1]]
        arms["change_colours"] = [[0.745098, 0.17255, 0.17255]]
        check(frame, [190, 44, 44])
        for stale in ([], [[1, 1, 1]], [[float("nan"), 0.17255, 0.17255]]):
            with self.subTest(stale=stale), self.assertRaisesRegex(ValueError, "arm tint"):
                arms["change_colours"] = stale
                check(frame, [190, 44, 44])

    def test_sierra_mixed_spawn_requires_both_halo1_models(self):
        frame = spawn()
        arms, held = frame["instances"]
        arms.update(family="translated", model_path=r"halo1\characters\cyborg\fp\fp")
        with self.assertRaisesRegex(ValueError, "held model"):
            check(frame, sandbox="halo1")
        held.update(family="translated", model_path=r"halo1\weapons\assault rifle\fp\fp")
        check(frame, sandbox="halo1")
        arms["model_path"] = r"halo3\characters\player\fp\fp"
        with self.assertRaisesRegex(ValueError, "arms"):
            check(frame, sandbox="halo1")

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
