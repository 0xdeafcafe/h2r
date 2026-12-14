#!/usr/bin/env python3
"""Check spawns and movement with a dedicated, settings-enabled h2 serve.

python3 -I scripts/h3-mp-check.py SOCKET [halo3:halo3_guardian ...]

Use --campaign with explicit cases for a campaign spawn. Otherwise each case loads Slayer. Use a disposable settings directory.
The default covers all three sandboxes on 11 Halo 3 and two older maps.
"""
import argparse
import json
import math
from pathlib import Path
import shutil
import subprocess
import sys

MAPS = ("guardian", "salvation", "chill", "construct", "cyberdyne", "deadlock",
        "isolation", "riverworld", "shrine", "snowbound", "zanzibar")
LEVELS = [f"halo3_{name}" for name in MAPS] + ["halo1_bloodgulch", "lockout"]
CASES = [f"{sandbox}:{level}" for sandbox in ("halo3", "halo2", "halo1") for level in LEVELS]
# Feet positions inside the two "out" boxes and the "up" cylinder.
# Both horizontal components point away from the cannon in the same sign.
GUARDIAN_PUSHES = (
    ("cannon_ii", [-1.41602, -0.08238, 16.89328], -1),
    ("cannon_iii", [4.26534, -19.247, 17.34771], 1),
    ("holy_light", [-11.28472, -10.06238, 15.97870], 0),
)


def check_launch(report, sandbox, pos, direction):
    if report["model"] != sandbox or len(report["ticks"]) != 90:
        raise ValueError("incomplete launcher probe or wrong movement model")
    rows = [report["initial"], *report["ticks"]]
    if not all(math.isfinite(v) for row in rows for v in row["position"]):
        raise ValueError("non-finite launcher position")
    peak = max(rows, key=lambda row: row["position"][2])["position"]
    dx, dy, rise = (x - y for x, y in zip(peak, pos))
    if rise < 1.5 or (direction and min(direction * dx, direction * dy) < 1):
        raise ValueError(f"missed launch, displacement at apex ({dx:.2f}, {dy:.2f}, {rise:.2f})")
    return rise


def guardian_launchers(call, case, captures):
    sandbox = case.split(":")[0]
    for name, pos, direction in GUARDIAN_PUSHES:
        call("sim.state.set", player="player.0", pos=pos, exact=True)
        report = call("probe.move", player=0, ticks=90, steps=[{"ticks": 90}])
        if captures:
            (captures / f"{sandbox}-guardian-{name}.json").write_text(json.dumps(report) + "\n")
        try:
            rise = check_launch(report, sandbox, pos, direction)
        except ValueError as error:
            raise ValueError(f"{name}: {error}") from error
        print(f"{case}\t{name}\trise={rise:.3f}", flush=True)


def check_walk(report, sandbox):
    if report["model"] != sandbox:
        raise ValueError(f"expected {sandbox} movement, got {report['model']}")
    rows = [report["initial"], *report["ticks"]]
    if len(rows) != 61:
        raise ValueError(f"expected 60 ticks, got {len(rows) - 1}")
    # A player falling through an instance can still move sideways. Check
    # stability *before* walking, so a slope or a drop ahead is legitimate.
    idle = [row["position"][2] for row in rows[:16]]
    z = idle[0]
    if not all(math.isfinite(height) for height in idle):
        raise ValueError("non-finite spawn height")
    if max(idle) - min(idle) > 0.1 or any(not abs(r["velocity"][2]) <= 1 for r in rows[:16]):
        raise ValueError(f"unstable spawn, z={z:.3f} to {idle[-1]:.3f}")
    origin = rows[15]["position"]
    distance = math.dist(origin[:2], rows[-1]["position"][:2])
    if not math.isfinite(distance) or distance < 0.1:
        raise ValueError(f"did not walk, distance={distance:.3f}")
    return z, distance


def check_scenario(call, level, actual):
    source, sep, stem = level.partition("/")
    if not sep:
        source, sep, stem = level.partition("_")
        if not sep or source not in ("halo1", "halo3"):
            source, stem = "halo2", level
    if actual not in (stem, f"{source}_{stem}"):
        raise ValueError(f"loaded {actual}, expected {level}")
    index = call("edit.tags", group="scnr", limit=16)
    path = next((t["name"] for t in index["tags"] if t["tag"] == index["scenario"]), None)
    # The map name alone cannot distinguish Last Resort from Zanzibar.
    prefix = {"halo1": "halo1\\", "halo2": "scenarios\\", "halo3": "halo3\\"}[source]
    if not path or not path.lower().startswith(prefix) or path.lower().split("\\")[-1] != stem:
        raise ValueError(f"loaded scenario {path!r}, expected {source}/{stem}")
    return path


def arm_colours(call):
    """Keep the render inputs without recording the player's profile name."""
    answer = call("player.appearance")
    live = (answer.get("live") or {}).get("look")
    primary = next((c["rgb"] for c in answer["colours"]
                    if live and c["name"] == live["primary"]), None)
    return {
        "setting": {k: answer["setting"][k] for k in ("primary", "secondary")},
        "live": {k: live[k] for k in ("primary", "secondary")} if live else None,
        "primary_rgb": primary,
        "pending": answer["pending"],
        "feature": answer["feature"],
    }


def capture(call, case, path):
    # At spawn, geometry can be queued behind the level loader. Record
    # that state and give the loader one bounded interval before capture.
    early = call("render.first_person")
    fp = early
    if early["outcome"] in ("unresident", "pipelines_warming"):
        call("session.wait", until={"phase": "gameplay", "map_ticks": early["at"]["map_ticks"] + 180},
             timeout_ms=220000)
        fp = call("render.first_person")
    player = call("sim.view", roots=["player"])["player"]["0"]
    units = call("sim.objects", kinds=["bipd"])["objects"]
    unit = next((u for u in units if int(u["id"], 16) == int(player["unit"], 16)), None)
    if not unit:
        raise ValueError("no player biped at capture")
    colours = arm_colours(call)
    camera = call("render.view.current")
    frame = call("render.capture")
    info = dict(case=case, scenario=path, camera=camera, player=player, unit=unit, arm_colours=colours,
                frame=frame, first_person=fp, first_person_at_spawn=early)
    return info


def check_first_person(fp, primary_rgb=None, sandbox="halo3"):
    """Require the selected sandbox’s arms and held model on an armed spawn."""
    if fp["outcome"] != "drawn" or not fp["submitted"]:
        raise ValueError(f"first-person frame missing: {fp['outcome']}")
    seen = set()
    for instance in fp["instances"]:
        path = (instance.get("model_path") or "").lower().replace("/", "\\")
        family = "translated" if sandbox == "halo1" else "halo3"
        if instance.get("family") != family or not path.startswith(sandbox + "\\"):
            continue
        if "\\characters\\" in path and "\\fp\\" in path:
            role = "arms"
        elif "\\weapons\\" in path:
            role = "held model"
        else:
            continue
        if not instance["parts_drawn"] or instance["parts_drawn"] != len(instance["parts"]):
            raise ValueError(f"{path}: incomplete first-person draw")
        for part in instance["parts"]:
            palette = part.get("palette")
            if not part["drawn"] or not palette or not palette["matrices"]:
                raise ValueError(f"{path}: missing part or transform")
            low, high = palette["axis_lengths"]
            if not 0.99 <= low <= high <= 1.01:
                raise ValueError(f"{path}: unexpected spawn scale {low}..{high}")
            if role == "arms" and primary_rgb is not None:
                colours = part.get("change_colours")
                rgb = colours[0] if colours else []
                if len(rgb) != 3 or not all(
                        math.isclose(x * 255, y, abs_tol=1) for x, y in zip(rgb, primary_rgb, strict=True)):
                    raise ValueError(f"{path}: arm tint {rgb} disagrees with live RGB {primary_rgb}")
        seen.add(role)
    missing = {"arms", "held model"} - seen
    if missing:
        raise ValueError(f"first-person draw missing {', '.join(sorted(missing))}")


def idle_timing(call):
    # The idle transition reads the level's original player row, even
    # when movement attributes live in a separate globals tag.
    def field(name):
        return call("edit.get", tag=r"globals\globals", group="matg",
                    path="block_130[0].first_person_" + name)["value"]
    return [*field("idle_time"), field("skip_fraction")]


def h3_jump_landed(rows):
    """From the tick before jump input, require launch and a grounded finish."""
    # The registered motor leaves the guest landing-delay bit unchanged.
    # Its own since_jump resets on launch, never on walking off an edge.
    states = [row.get("store", {}).get("h3", {}) for row in rows]
    if not states or states[0].get("mode") != "ground" or states[-1].get("mode") != "ground":
        return False
    launched = False
    previous = None
    for state in states:
        mode = state.get("mode")
        if (mode, state.get("grounded")) not in (("ground", True), ("airborne", False)):
            return False
        if previous == "ground" and mode == "airborne" and state.get("since_jump") == 0:
            launched = True
        previous = mode
    return launched


def check_jump(report, sandbox):
    rows = report["ticks"]
    if report["model"] != sandbox or len(rows) != 80:
        raise ValueError("wrong movement model or incomplete jump trace")
    z = report["initial"]["position"][2]
    heights = [r["position"][2] - z for r in rows]
    if not all(map(math.isfinite, heights)):
        raise ValueError("non-finite jump trajectory")
    rise = max(heights)
    if sandbox == "halo3" and not h3_jump_landed(rows[4:]):
        raise ValueError("Halo 3 motor did not confirm jump launch and landing")
    if rise < 0.5 or abs(heights[-1]) > 0.1 or (sandbox != "halo3" and rows[-1]["airborne"]):
        raise ValueError(f"standing jump rose {rise:.3f}, finished {heights[-1]:.3f} above spawn")
    return rise


# Two level landings from the supplied Xbox 360 collision surface rings
# on Last Resort. The approach is 1.38 world units from the lip in each.
# Source and target surface indices are 2194/2297 and 2347/2365.
LEDGES = (
    ("south", [6.09411, -23.57999, 8.84023], 90, 9.877526),
    ("southwest", [-6.43277, -23.57999, 8.84023], 90, 9.877526),
)


def check_ledge(report, start, yaw, target, jumping):
    rows = report["ticks"]
    if report["model"] != "halo3" or len(rows) != 104:
        raise ValueError("wrong movement model or incomplete ledge trace")
    angle = math.radians(yaw)
    dx, dy = math.cos(angle), math.sin(angle)
    def local(row):
        x, y, z = (v - s for v, s in zip(row["position"], start))
        if not all(math.isfinite(v) for v in (x, y, z)):
            raise ValueError("non-finite ledge position")
        return dx*x + dy*y, dx*y - dy*x, z

    if any(math.dist(local(r), (0, 0, 0)) > 0.07 for r in rows[16:20]):
        raise ValueError("did not settle at measured approach")
    points = [local(r) for r in rows]
    rise = max(z for _, _, z in points)
    forward = points[-1][0]
    if not 0.03 < points[25][0] < 0.26 or abs(points[25][1]) > 0.07:
        raise ValueError("missing six-tick approach to ledge")
    if jumping:
        if not h3_jump_landed(rows[25:]):
            raise ValueError("no grounded jump and landing")
        for row, (x, y, z) in zip(rows[-8:], points[-8:]):
            if (not row["store"]["h3"]["grounded"] or abs(start[2] + z - target) > 0.05
                    or not 1.45 < x < 4.40 or abs(y) > 0.65):
                raise ValueError(f"missed landing, end distance {forward:.3f}, rise {rise:.3f}")
    elif not 0.45 < forward < 1.38 or rise > 0.15:
        raise ValueError(f"walk control did not stop at ledge, distance {forward:.3f}, rise {rise:.3f}")
    return forward, rise


def last_resort_ledges(call, captures):
    # The preceding walk probe can leave velocity on the biped. Exact
    # teleport preserves it, so settle on neutral input before positioning.
    call("probe.move", player=0, ticks=40, steps=[{"ticks": 40}])
    failures = []
    for name, start, yaw, height in LEDGES:
        for jumping in (False, True):
            step = "jump" if jumping else "walk"
            call("sim.state.set", player="player.0", pos=[*start[:2], start[2] + 0.025],
                 exact=True, yaw=yaw, pitch=0)
            steps = [
                {"ticks": 20}, {"ticks": 6, "left": [0, 1]},
                {"ticks": 2, "left": [0, 1], "buttons": ["a"] if jumping else []},
                {"ticks": 38, "left": [0, 1]}, {"ticks": 38},
            ]
            report = call("probe.move", player=0, ticks=sum(s["ticks"] for s in steps), steps=steps)
            if captures:
                path = captures / f"last-resort-{name}-{step}"
                path.with_suffix(".json").write_text(json.dumps(report) + "\n")
                shutil.copyfile(call("render.capture")["path"], path.with_suffix(".png"))
            try:
                forward, rise = check_ledge(report, start, yaw, height, jumping)
                print(f"Last Resort {name} {step}  forward={forward:.3f} rise={rise:.3f}", flush=True)
            except ValueError as error:
                failures.append(f"{name} {step} {error}")
    if failures:
        raise ValueError(", ".join(failures))


# Last Resort's device group 0, "gate", starts at zero and changes once.
# scnr machine slots 1 and 2 share it with control slot 0. Slot 0 of the
# machine list is the wheel; compare complete definitions, not order.
GATE_TAGS = r"halo3\objects\levels\multi\zanzibar"
GATE_CONTROL = GATE_TAGS + r"\gate_control\house_gate_control"
GATE_MACHINES = {
    "house_gate": [7.097287, -24.665037, 2.105722],
    "zan_barricade": [15.424292, -27.152880, 2.128611],
}


def gate_devices(page, endpoint, previous=None):
    """Identify the exact placements and read normalized travel on live animation channels."""
    if page.get("more"):
        raise ValueError("incomplete Last Resort device list")
    ids = {}
    for name, pos in GATE_MACHINES.items():
        path = f"{GATE_TAGS}\\{name}\\{name}"
        matches = [m for m in page["objects"] if m["kind"] == "machine" and m.get("tag_name") == path]
        if len(matches) != 1:
            raise ValueError(f"expected one Last Resort {name}, got {len(matches)}")
        machine = matches[0]
        ids[name] = machine["id"]
        if previous is None:
            if not math.dist(machine["pos"], pos) < 0.05:
                raise ValueError(f"wrong {name} placement")
        elif ids[name] != previous[name]:
            raise ValueError(f"{name} was replaced during gate operation")
        # world.query only publishes position for a placed machine with a
        # position graph and animation. Its world origin need not move.
        value = machine.get("position")
        if type(value) not in (int, float) or not 0 <= value <= 1 or abs(value - endpoint) > 0.001:
            raise ValueError(f"{name} travel {value}, expected {endpoint}")
    if len(set(ids.values())) != len(ids):
        raise ValueError("gate and barricade have the same handle")
    return ids


def check_last_resort_wheel(before, after):
    """Slot 0 is an independent powered gear. Check its drive and the evaluated pose."""
    def reading(page):
        wheel = GATE_TAGS + r"\big_wheel\big_wheel"
        matches = [m for m in page["objects"] if m.get("tag_name") == wheel and m["kind"] == "machine"]
        if len(matches) != 1 or matches[0].get("placement") != 0:
            raise ValueError("expected one big_wheel in machine slot 0")
        machine = matches[0]
        device = machine.get("device") or {}
        if not (device.get("animated") and device.get("power") == 1 and device.get("pose_dirty") is False):
            raise ValueError("big_wheel has no powered, evaluated position animation")
        phase = machine.get("position")
        if type(phase) not in (int, float) or not 0 <= phase <= 1:
            raise ValueError(f"invalid big_wheel travel {phase}")
        # The device:position overlay has five quarter-turn keys about Y.
        # Interpolate the two adjacent quaternions, then normalize before
        # rotating X. A rotating channel alone cannot prove the node moved.
        quadrant, t = divmod(phase * 4, 1)
        half = t * math.sqrt(0.5)
        angle = quadrant * math.pi / 2 + 2 * math.atan2(half, 1 - t + half)
        forward = device.get("node_forward")
        expected = [math.cos(angle), 0, -math.sin(angle)]
        if not isinstance(forward, list) or len(forward) != 3 or not math.dist(forward, expected) <= 0.001:
            raise ValueError(f"big_wheel node {forward} disagrees with travel {phase}")
        return machine["id"], phase, page["at"]["map_ticks"]

    first, start, tick = reading(before)
    last, end, later = reading(after)
    if last != first or before["at"].get("activation") != after["at"].get("activation"):
        raise ValueError("big_wheel was replaced during gate operation")
    # mach position rate 0.04 turns/s at 30 Hz. Use the observed interval,
    # which includes capture and input latency and can cross position 1.
    turns = (later - tick) / 750
    if later <= tick or start == end or abs(math.remainder(end - start - turns, 1.0)) > 0.001:
        raise ValueError(f"big_wheel travel {start} to {end} over {later - tick} ticks")
    return turns


def last_resort_gate(call, case, captures):
    """Set up the approach, then use the local player's ordinary action button."""
    sandbox = case.split(":")[0]
    evidence = dict(case=case)
    try:
        # Neutralize velocity from the spawn walk. Disc BSP surface 1976
        # is at z=5.10, just north of the panel on the upper walkway.
        call("probe.move", player=0, ticks=40, steps=[{"ticks": 40}])
        pos = [0.897056, -23.2326, 5.125]
        call("sim.state.set", player="player.0", pos=pos, exact=True)
        call("session.wait", until={"ticks": 30}, timeout_ms=90000)
        page = evidence["control"] = call("world.query", kind=["control"], tag=GATE_CONTROL)
        if page["total"] != 1 or page["objects"][0].get("tag_name") != GATE_CONTROL:
            raise ValueError("expected one Last Resort gate control")
        switch = page["objects"][0]
        if not math.dist(switch["pos"], [0.897056, -23.782600, 5.359110]) < 0.05:
            raise ValueError("wrong gate control placement")
        # ctrl bounding sphere (+0x08), radius 0.25. Aim from this
        # sandbox's actual eye so a change of player model is harmless.
        target = list(switch["pos"])
        target[2] += 0.25
        approach = evidence["approach"] = call("sim.interaction", user=0)
        eye = approach.get("eye")
        if not eye or not 0.1 < math.dist(eye, target) < 0.85:
            raise ValueError("player did not settle in front of the gate control")
        distance = math.dist(eye, target)
        facing = [(v - p) / distance for v, p in zip(target, eye)]
        call("sim.state.set", player="player.0", facing=facing)
        call("session.wait", until={"ticks": 10}, timeout_ms=90000)
        before = evidence["before"] = call("world.query", kind=["machine"], tag=GATE_TAGS)
        machines = gate_devices(before, 0)
        selected = evidence["selected"] = call("sim.interaction", user=0)
        record = selected.get("record") or {}
        if (not selected.get("unit") or selected["unit"] != approach.get("unit") or record.get("kind") != 3
                or "control." + record["object"][2:].lower() != switch["id"].lower()):
            raise ValueError("player did not select the Last Resort gate control")
        if captures:
            shutil.copyfile(call("render.capture")["path"], captures / f"{sandbox}-last-resort-switch.png")
        try:
            pad = evidence["pad"] = call("input.pad", player=0, steps=[dict(buttons=["x"], ticks=45)])
            if not pad["open"]:
                raise ValueError("player zero has no open pad")
            # Both machines travel at 0.25 per second. Allow a full four
            # seconds after the 45-tick hold, plus half a second to settle.
            call("session.wait", until={"ticks": 180}, timeout_ms=180000)
        finally:
            call("input.release", player=0)
        after = evidence["after"] = call("world.query", kind=["machine"], tag=GATE_TAGS)
        gate_devices(after, 1, machines)
        turns = evidence["wheel_turns"] = check_last_resort_wheel(before, after)
        settled = evidence["settled"] = call("sim.interaction", user=0)
        if settled.get("unit") != selected["unit"] or (settled.get("record") or {}).get("object") == record["object"]:
            raise ValueError("player changed or the one-use control is still offered")
        print(f"{case}\tgate\thouse_gate=1 zan_barricade=1 wheel_turns={turns:.4f}", flush=True)
    finally:
        if captures:
            (captures / f"{sandbox}-last-resort-gate.json").write_text(json.dumps(evidence, indent=2) + "\n")


def check_loadout(path, campaign, player):
    # The command centre starts with both profile item references null.
    unarmed = campaign and path.lower() == r"halo3\levels\solo\020_base\020_base"
    if unarmed and player.get("ammo"):
        raise ValueError("unexpected starting loadout in the Crow's Nest command centre")
    if not unarmed and not player.get("ammo"):
        raise ValueError("no starting weapon at spawn")


def check_player_biped(call, unit, sandbox):
    if not unit:
        raise ValueError("no player biped")
    bipeds = call("edit.tags", group="bipd", limit=512)["tags"]
    biped = next((t["name"] for t in bipeds if t["tag"] == unit["definition"]), None)
    source = (biped or "").lower().partition("\\")[0]
    actual = source if source in ("halo1", "halo3") else "halo2"
    if not biped or actual != sandbox:
        raise ValueError(f"expected {sandbox} player, got {biped!r}")
    return biped


def select_sandbox(call, sandbox, campaign):
    # The map cache key covers both the base preset and campaign overrides.
    # Set both so a previous multiplayer case cannot change a campaign build.
    call("settings.set", key="game.sandbox", value=sandbox)
    if campaign:
        call("settings.set", key="game.sandbox.campaign", value=sandbox)
        for axis in ("characters", "campaign.hud", "campaign.weapons", "campaign.vehicles",
                     "campaign.bipeds", "campaign.gameplay"):
            call("settings.set", key="game.sandbox." + axis, value="sandbox")


def spawn_walk_steps(crows_nest_route):
    # The full walk crosses Cave A before the command centre sample.
    # Keep the same stability window, total duration and distance check.
    moving = 5 if crows_nest_route else 40
    return [{"ticks": 15}, {"left": [0, 1], "ticks": moving}, {"ticks": 45 - moving}]


def run(call, case, captures=None, campaign=False, jump=False, first_person=False, *,
        crows_nest=False):
    sandbox, level = case.split(":", 1)
    if call("session.status")["at"]["phase"] == "gameplay":
        call("game.menu")
    call("session.wait", until={"phase": "menu"}, timeout_ms=220000)
    select_sandbox(call, sandbox, campaign)
    load = call("game.load", scenario=level)
    kind = "campaign" if campaign else "multiplayer"
    if not load["queued"] or load["kind"] != kind:
        raise ValueError(f"load refused: {load}")
    state = call("session.wait", until={"phase": "gameplay", "map_ticks": 150},
                 timeout_ms=220000)
    path = check_scenario(call, level, state["at"]["map"])
    if state["at"]["mode"] != kind:
        raise ValueError(f"expected {kind}, got {state['at']['mode']}")
    if not campaign:
        rules = call("rules.state")
        if not rules["running"] or rules.get("script", "").lower() != "slayer":
            raise ValueError(f"expected Slayer, got {rules.get('refused') or rules.get('script')}")
    view = call("sim.view", roots=["player"])
    player = view["player"].get("0") or {}
    if player.get("health", 0) <= 0:
        raise ValueError("no live player at spawn")
    info = capture(call, case, path) if captures else None
    if info:
        unit = info["unit"]
    else:
        units = call("sim.objects", kinds=["bipd"])["objects"]
        unit = next((u for u in units if int(u["id"], 16) == int(player["unit"], 16)), None)
    biped = check_player_biped(call, unit, sandbox)
    if info:
        info["player_biped"] = biped
        info["mode"] = kind
        if not campaign:
            info["rules"] = rules["script"]
        info["eye_height"] = info["camera"]["eye"][2] - info["player"]["pos"][2]
        captures.mkdir(parents=True, exist_ok=True)
        name = case.replace(":", "-").replace("/", "_").replace("\\", "_")
        shutil.copyfile(info["frame"]["path"], captures / f"{name}.png")
        destination = captures / f"{name}.json"
        destination.write_text(json.dumps(info, indent=2) + "\n")
        if first_person and sandbox == "halo1":
            check_first_person(info["first_person"], sandbox=sandbox)
        elif first_person:
            timing = idle_timing(call)
            info["idle_timing"] = timing
            destination.write_text(json.dumps(info, indent=2) + "\n")
            if timing != [15, 45, 0.75]:
                raise ValueError(f"unexpected Halo 3 first-person idle timing: {timing}")
            primary = None
            if not campaign:
                primary = info["arm_colours"]["primary_rgb"]
                if not primary or len(primary) != 3:
                    raise ValueError("no live primary colour for the free-for-all spawn")
            check_first_person(info["first_person"], primary)
    check_loadout(path, campaign, player)
    if jump:
        trace = call("probe.move", player=0, ticks=80,
                     steps=[{"ticks": 5}, {"buttons": ["a"], "ticks": 2}, {"ticks": 73}])
        if info:
            info["jump"] = trace
            destination.write_text(json.dumps(info, indent=2) + "\n")
        rise = check_jump(trace, sandbox)
        if info:
            info["jump_rise"] = rise
        print(f"{case}\tjump_rise={rise:.3f}", flush=True)
    report = call("probe.move", player=0, ticks=60,
                  steps=spawn_walk_steps(crows_nest))
    result = check_walk(report, sandbox)
    if info:
        info["movement"] = report["model"]
        info["walk_distance"] = result[1]
        destination.write_text(json.dumps(info, indent=2) + "\n")
    return result


def checkpoint_written(start, row):
    """A request alone or an already valid slot cannot prove a write."""
    cp = row["checkpoint"]
    before = start["checkpoint"]
    slot = cp["slot"]
    previous = {c["seq"] for c in start["saves"]}
    return (any(c["seq"] not in previous for c in row["saves"])
            and slot is not None and cp["valid"][slot]
            and (slot != before["slot"] or not before["valid"][slot])
            and not cp["saving"] and cp["save_level"] == 0)


def check_sierra_teams(squads, actors, calls):
    """Check actual units, since a squad team of zero inherits the biped."""
    pairs = [(int(c["args"][0], 16) & 0xffff, int(c["args"][1], 16) & 0xffff)
             for c in calls if c.get("script") == "mission_jungle"]
    if pairs != [(3, 1), (1, 3), (2, 1), (1, 2), (3, 2), (2, 3)]:
        raise ValueError(f"unexpected mission_jungle alliances: {pairs}")
    expected = {"sq_johnson_marines": 2, "sq_marines": 2, "sq_arbiter": 3,
                "sq_jw_u_cov_01": 7, "sq_jw_u_cov_01_heroic": 7, "sq_jw_u_cov_01_grunts": 7}
    for squad in squads:
        name = squad["name"]
        if name not in expected or not squad["actors"]:
            continue
        teams = [a["team"] for a in actors if a["squad"] == squad["index"]]
        if not teams or any(team != expected[name] for team in teams):
            raise ValueError(f"{name}: expected team {expected[name]}, got {teams}")


def check_jungle_rank(squads, actors, characters):
    """Use the spawned actor's char datum, not the squad default inherited by a start."""
    indices = {s["index"] for s in squads if s["name"] in ("sq_jw_u_cov_01", "sq_jw_u_cov_01_heroic")}
    expected = r"halo3\objects\characters\brute\ai\brute_captain_major_no_grenade"
    captains = [a for a in actors if a["squad"] in indices]
    ranks = [characters.get(a["character"]) for a in captains]
    if ranks != [expected]:
        raise ValueError(f"Jungle Walk expected one Captain Major, got {ranks}")
    return captains[0]


def check_captain_appearance(unit, markers):
    """The source Captain Major has major armor and helmet, plus the default body."""
    handle = unit.rsplit(".", 1)[-1].removeprefix("0x")
    node = markers.get("node_array", {})
    regions = node.get("region_bytes", [])
    if (markers.get("owner") != handle or not node.get("readable") or len(regions) < 6
            or (regions[0], regions[1], regions[5]) != (1, 0, 1)):
        raise ValueError(f"Captain Major {unit} lacks its armor, body or helmet permutations: {regions}")


def check_jungle_support(readings):
    """Use unambiguous floors. Pathfinding populates the sector on demand."""
    verified = 0
    for unit, reading in readings.items():
        support = reading["support"]
        contacts = support.get("contacts", [])
        if len(contacts) != 1:
            continue
        contact = contacts[0]
        key = int(contact["key"], 16)
        if (key >> 29 != 1 or int(contact["flags"], 16) & 2 or contact["normal"][2] < 0.9
                or math.dist(contact["normal"], support["normal"]) > 0.01
                or math.dist(contact["point"], reading["pos"]) > 0.05):
            continue
        surface, _, instance = (int(w, 16) for w in support["words"][:3])
        if (not support["copied"] or instance != 0xffffffff or surface != (key & 0xffff)
                or not math.dist(contact["point"], support["contact_point"]) < 1e-4):
            raise ValueError(f"Jungle Walk 03: {unit} lost its floor contact {contact['key']}")
        verified += 1
    if not verified:
        raise ValueError("Jungle Walk 03: no unambiguous structure contact to verify")
    return verified


def check_jungle_floor(call, centre, readings):
    """The player's instance query must not lose the static floor at JW03."""
    for name, flags in (("structure", 1), ("with_instances", 5)):
        hit = call("collision.trace", start=centre, delta=[0, 0, -2], flags=flags)
        readings[name] = hit
        if not hit["hit_type"] or not 0 <= hit["fraction"] <= 1:
            raise ValueError(f"Jungle Walk 03: missing floor with {name}")
    if readings["with_instances"]["fraction"] > readings["structure"]["fraction"] + 1e-5:
        raise ValueError("Jungle Walk 03: instance trace passed through the structure")


def crater_revert(call, saved, moved, sample):
    """Restore the first save after advancing to the next objective."""
    cp = saved["checkpoint"]
    if (cp["slot"] is None or cp["last_save_tick"] is None
            or saved["objectives"].get("g_cc_obj_control") != 1
            or moved["objectives"].get("g_cc_obj_control") != 2
            or math.dist(saved["player"]["pos"], moved["player"]["pos"]) < 2):
        raise ValueError("Crater revert requires distinct positions and objectives 1 and 2")
    moved["revert"] = call("campaign.revert", activation=cp["at"]["activation"],
                           slot=cp["slot"], last_save_tick=cp["last_save_tick"])
    call("session.wait", until={"ticks": 15}, timeout_ms=30000)
    restored = sample("tv_cc_01_restored")
    after = restored["checkpoint"]
    if (after["revert_requested"] or after["revert_refused"]
            or after["reverted_tick"] < 0
            or after["reverted_tick"] == moved["checkpoint"]["reverted_tick"]
            or after["at"]["map"] != cp["at"]["map"]
            or restored["objectives"] != saved["objectives"]
            or not math.dist(saved["player"]["pos"], restored["player"]["pos"]) < 1):
        raise ValueError("Crater revert did not restore the checkpoint stamp, player and objectives")
    return restored


def sierra_route(call, case, captures, *, revert=False):
    """Exercise the exported script gates without claiming a traversal."""
    route = call("campaign.route")
    centres = {r["trigger"]: r["centre"] for r in route["route"]}
    name = case.split(":")[0] + "-sierra"
    evidence = dict(case=case, method="controlled room placements near trigger centres", route=route, samples=[])
    destination = captures / f"{name}-route.json"

    def sample(trigger, placed=False):
        state = call("sim.view", roots=["player", "at"])
        objectives = {g["name"]: g["value"]["number"] for g in call("hs.globals")["globals"]
                      if g["name"] in ("g_cc_obj_control", "g_jw_obj_control")}
        squads = call("sim.ai.squads")["squads"]
        actors = {s["name"]: s["actors"] for s in squads}
        row = dict(trigger=trigger, placed=placed, at=state["at"], player=state["player"].get("0"),
                   objectives=objectives, actors=actors,
                   saves=call("hs.calls", builtin="game_save")["calls"],
                   placements=call("hs.calls", builtin="ai_place")["calls"],
                   checkpoint=call("campaign.checkpoint"))
        if trigger in ("start", "tv_jw_03"):
            row["ai"] = call("world.ai", movement=True)
            row["squads"] = squads
            if trigger == "start":
                evidence["alliances"] = call("hs.calls", builtin="ai_allegiance")["calls"]
            elif case.startswith("halo3:"):
                row["characters"] = {t["tag"]: t["name"] for t in call("edit.tags", group="char", limit=512)["tags"]}
                row["support"] = {}
                for actor in row["ai"]["actors"]:
                    if actor["team"] == 7:
                        obj = call("world.object", id=actor["unit"])["object"]
                        row["support"][actor["unit"]] = dict(pos=obj["pos"], support=obj["physics"]["support"])
        evidence["samples"].append(row)
        destination.write_text(json.dumps(evidence, indent=2) + "\n")
        if "ai" in row:
            check_sierra_teams(squads, row["ai"]["actors"], evidence["alliances"])
        if "support" in row:
            captain = check_jungle_rank(squads, row["ai"]["actors"], row["characters"])
            unit = captain["unit"]
            if not unit:
                raise ValueError("Jungle Walk Captain Major has no live unit")
            row["captain_model"] = call("object.markers", object=unit.rsplit(".", 1)[-1])
            destination.write_text(json.dumps(evidence, indent=2) + "\n")
            check_captain_appearance(unit, row["captain_model"])
            check_jungle_support(row["support"])
        if not row["player"] or row["player"].get("health", 0) <= 0:
            raise ValueError(f"{trigger}: player died during route probe")
        return row

    first_save = None
    start = sample("start")
    evidence["floor"] = {}
    try:
        check_jungle_floor(call, centres["tv_jw_03"], evidence["floor"])
    finally:
        destination.write_text(json.dumps(evidence, indent=2) + "\n")
    for squad in ("sq_johnson_marines", "sq_arbiter", "sq_marines"):
        if not start["actors"].get(squad):
            raise ValueError(f"no living actors in {squad} at spawn")
    gates = [(f"tv_cc_{n:02}", "g_cc_obj_control", n) for n in range(1, 12)]
    if revert:
        # After the restore, reaching gate 02 a second time checks that
        # the restored objective thread can still advance.
        gates.insert(2, gates[1])
    gates.append(("tv_enc_jungle_walk", None, 0))
    gates.extend(("tv_jw_06a" if n == 6 else f"tv_jw_{n:02}", "g_jw_obj_control", n)
                 for n in range(1, 9))
    row = start
    for step, (trigger, control, expected) in enumerate(gates):
        if trigger not in centres:
            raise ValueError(f"script route lacks {trigger}")
        # A trigger's centre can be inside collision. Let the engine find
        # a nearby floor, then use the objective to verify the gate fired.
        # Adjacent volumes overlap. If the script already advanced, let
        # the player land instead of moving a falling unit a second time.
        placed = control is None or row["objectives"].get(control, -1) < expected
        if placed:
            # The centre of 02 is obstructed for the Halo 1 player.
            # BSP 0 sector 159 is inside 02 alone, before the zone change.
            pos = [-38.292, 165.065, 8.983] if trigger == "tv_jw_02" else centres[trigger]
            call("sim.state.set", player="player.0", pos=pos)
        # The source wait at 05 has a 30-tick polling period.
        settle = {"tv_cc_01": 45, "tv_jw_03": 42, "tv_jw_05": 42}.get(trigger, 9)
        call("session.wait", until={"ticks": settle}, timeout_ms=30000)
        row = sample(trigger, placed)
        if placed:
            row["requested_position"] = pos
            destination.write_text(json.dumps(evidence, indent=2) + "\n")
        if trigger == "tv_cc_01":
            if row["checkpoint"]["save_level"] or row["checkpoint"]["saving"]:
                call("session.wait", until={"ticks": 215}, timeout_ms=30000)
                row = sample("tv_cc_01_settled")
            first_save = row
            # Keep testing the independent script gates even on a failed save.
        if control and row["objectives"].get(control, -1) < expected:
            raise ValueError(f"{trigger}: {control} did not reach {expected}")
        if revert and step == 1:
            if not checkpoint_written(start, first_save):
                raise ValueError("Crater revert needs a completed first checkpoint")
            row = crater_revert(call, first_save, row, sample)
            print(f"{case}  Crater checkpoint restored, replaying 02", flush=True)
            continue
        if trigger == "tv_jw_03":
            actors = row["actors"]
            if not actors.get("sq_jw_u_cov_01_grunts") or not any(
                    actors.get(key) for key in ("sq_jw_u_cov_01", "sq_jw_u_cov_01_heroic")):
                raise ValueError(f"{trigger}: expected live Brute and Grunt squads")
            frame = call("render.capture")
            shutil.copyfile(frame["path"], captures / f"{name}-encounter.png")
        print(f"{case}\t{trigger}\tactors={sum(row['actors'].values())}\t"
              f"save_requests={len(row['saves'])}", flush=True)
    if not checkpoint_written(start, first_save):
        raise ValueError(f"tv_cc_01: first checkpoint write unconfirmed: {first_save['checkpoint']}")
    if len({c["seq"] for r in evidence["samples"] for c in r["saves"]}) < 6:
        raise ValueError("missing scripted saves across crater and Jungle Walk")


def workertown_route(call, case, captures):
    """Check trigger order, objective state and actual saves, independent of traversal."""
    route = call("campaign.route")
    centres = {item["trigger"]: item["centre"] for item in route["route"]}
    destination = captures / (case.split(":")[0] + "-workertown-route.json")
    evidence = dict(case=case, method="controlled Workertown placements and a walk through Warehouse switch 4",
                    route=route, samples=[])

    def sample(trigger):
        state = call("sim.view", roots=["player", "at"])
        globals_ = call("hs.globals")["globals"]
        control = next((g["value"]["number"] for g in globals_ if g["name"] == "g_wt_obj_control"), None)
        row = dict(trigger=trigger, player=state["player"].get("0"), at=state["at"], control=control,
                   saves=call("hs.calls", builtin="game_save")["calls"],
                   checkpoint=call("campaign.checkpoint"))
        evidence["samples"].append(row)
        destination.write_text(json.dumps(evidence, indent=2) + "\n")
        if not row["player"] or row["player"].get("health", 0) <= 0:
            raise ValueError(f"{trigger}: player died during Workertown check")
        if control is None:
            raise ValueError(f"{trigger}: missing g_wt_obj_control")
        return row

    # Trigger 10 sits inside transfer 4, where PLAYER_PLACE_NEAR refuses
    # placements. Walk from the actual settled WT09 player. Sectors 934
    # through 936 share the same strip in source BSP 0 and both H2 slots.
    def walk_gate(prior):
        links = [r for r in route["switches"] if r["volume"] == 4]
        before = call("sim.bsps")
        if (len(links) != 1 or (links[0]["from"], links[0]["to"]) != (0, 1)
                or (before["active"], before["loaded"]) != (0, 0) or prior["control"] != 9):
            raise ValueError("tv_wt_10: expected Workertown control 9 and switch 4 from 0 to 1")
        start = [-97.331, 8.108, -0.350]
        end = [-89.900, 8.100, -0.458]
        walk = evidence["warehouse_switch"] = dict(start=start, end=end, before=before)

        def floor(label):
            hit = call("collision.trace", start=[*end[:2], 0.1], delta=[0, 0, -1], flags=1)
            walk[label] = hit
            destination.write_text(json.dumps(evidence, indent=2) + "\n")
            if not hit["hit_type"] or not 0 <= hit["fraction"] <= 1:
                raise ValueError(f"tv_wt_10: missing retained floor {label}")
            return 0.1 - hit["fraction"]

        surface = floor("floor_before")
        walk["movement"] = walk_transfer(call, start, end, 105)
        call("session.wait", until={"ticks": 45}, timeout_ms=90000)
        row = sample("tv_wt_10")
        walk["after"] = bsp = call("sim.bsps")
        faults = walk["faults"] = call("hs.faults")["faults"]
        height = floor("floor_after")
        if (bsp["active"], bsp["loaded"]) != (1, 1) or faults:
            raise ValueError(f"tv_wt_10: automatic transfer failed: {bsp}, faults={faults}")
        player = row["player"]
        # Deck contact can sit 0.108 above the base mesh.
        if (not player.get("unit") or player["unit"] != prior["player"].get("unit")
                or player["physics"]["airborne"]
                or not math.dist(player["pos"][:2], end[:2]) <= 1.5
                or not abs(height - surface) <= 0.03
                or not abs(player["pos"][2] - height) <= 0.16):
            raise ValueError("tv_wt_10: player or retained floor changed during the walk")
        return row

    def record_walk_failure(error):
        # A failed capture leaves no movement rows. Keep any later reads
        # separate from the proof samples and never retry the walk.
        failure = {"reason": str(error)}
        evidence.setdefault("warehouse_switch", {})["failure"] = failure
        destination.write_text(json.dumps(evidence, indent=2) + "\n")
        if isinstance(error, subprocess.TimeoutExpired):
            return
        for method, params in (("sim.view", {"roots": ["player", "at"]}), ("sim.bsps", {}),
                               ("hs.globals", {}), ("hs.faults", {}), ("campaign.checkpoint", {})):
            try:
                report = call(method, rpc_timeout=5, **params)
                if method == "hs.globals":
                    report["globals"] = [g for g in report["globals"] if g["name"] == "g_wt_obj_control"]
                failure[method] = report
            except (RuntimeError, ValueError, KeyError, subprocess.TimeoutExpired) as detail:
                failure[method] = {"error": str(detail)}
                if isinstance(detail, subprocess.TimeoutExpired):
                    break
        destination.write_text(json.dumps(evidence, indent=2) + "\n")

    first = row = sample("start")
    for n in range(1, 15):
        trigger = f"tv_wt_{n:02}"
        if trigger not in centres:
            raise ValueError(f"script route lacks {trigger}")
        if n == 10:
            try:
                row = walk_gate(row)
            except (RuntimeError, ValueError, KeyError, subprocess.TimeoutExpired) as error:
                record_walk_failure(error)
                raise
        else:
            if row["control"] < n:
                call("sim.state.set", player="player.0", pos=centres[trigger])
                call("session.wait", until={"ticks": 45}, timeout_ms=90000)
            row = sample(trigger)
        if row["checkpoint"]["saving"] or row["checkpoint"]["save_level"]:
            call("session.wait", until={"ticks": 215}, timeout_ms=180000)
            row = sample(trigger + "_settled")
        # The second gate wakes a scene without assigning control to two.
        if n != 2 and row["control"] < n:
            raise ValueError(f"{trigger}: objective stalled at {row['control']}")
        print(f"{case}  {trigger}  control={row['control']}  saves={len(row['saves'])}", flush=True)
    if not any(checkpoint_written(first, r) for r in evidence["samples"][1:]):
        raise ValueError("no new Workertown checkpoint confirmed")
    if len({c["seq"] for r in evidence["samples"] for c in r["saves"]}) < 5:
        raise ValueError("missing Workertown save requests")


def crows_nest_route(call, case, captures):
    """Verify the opening through Hangar A position 3 on the loaded map."""
    route = call("campaign.route")
    path = captures / (case.split(":")[0] + "-crows-nest-route.json")
    evidence = dict(case=case, method="controlled placements and walks through switches 153 and 155",
                    route=route, placements=[], samples=[])

    def sample(label):
        state = call("sim.view", roots=["player", "at"])
        controls = {g["name"]: g["value"].get("number") for g in call("hs.globals")["globals"]}
        row = dict(trigger=label, at=state["at"], player=state["player"].get("0"),
                   control=controls.get("base_obj_control"), insertion=controls.get("g_insertion_index"),
                   position=controls.get("var_hangar_a_pos"),
                   bsp=call("sim.bsps"), saves=call("hs.calls", builtin="game_save")["calls"],
                   shown=call("hs.calls", builtin="objectives_show_up_to")["calls"],
                   faults=call("hs.faults")["faults"], checkpoint=call("campaign.checkpoint"))
        if label == "hangar_a_entrance_trig":
            for key, name in (("regroup", "volume_teleport_players_not_inside"),
                              ("close", "device_set_position_immediate")):
                row[key] = [c for c in call("hs.calls", builtin=name)["calls"]
                            if c.get("script") == "020_04_hangar_a"]
        if label in ("hangar_a_start_trig", "hangar_a_door_entrance_trig", "hangar_a_var03"):
            signals = ("phantom_ready", "hangar_a_perf_hack")
            row["attack_linked"] = all(name in controls for name in signals)
            if row["attack_linked"]:
                row["attack"] = {name: call("hs.calls", builtin=name)["calls"] for name in (
                    "ai_place", "cs_run_command_script", "vehicle_load_magic", "vehicle_unload")}
        evidence["samples"].append(row)
        path.write_text(json.dumps(evidence, indent=2) + "\n")
        origin = evidence["samples"][0]
        checkpoint = row["checkpoint"]
        if (checkpoint["revert_requested"] or checkpoint["reverted_tick"] != origin["checkpoint"]["reverted_tick"]
                or row["at"]["tick"] < origin["at"]["tick"]):
            raise ValueError(f"{label}: Crow's Nest reverted during the route")
        if not row["player"] or row["player"].get("health", 0) <= 0 or row["faults"]:
            raise ValueError(f"{label}: missing player or script faults")
        return row

    def floor(record, phase, pos):
        readings = record[phase] = {}
        for flags in (1, 5):
            hit = call("collision.trace", start=[*pos[:2], pos[2] + 0.5], delta=[0, 0, -1], flags=flags)
            readings[flags] = hit
            path.write_text(json.dumps(evidence, indent=2) + "\n")
            if not hit["hit_type"] or not abs(hit["fraction"] - 0.65) < 0.02:
                raise ValueError(f"{record['trigger']}: expected floor in sector {record['sector']} {phase}")

    def place(label, pos, ticks, sector):
        placement = dict(trigger=label, sector=sector, pos=pos)
        evidence["placements"].append(placement)
        floor(placement, "before", pos)
        try:
            call("sim.state.set", player="player.0", pos=pos)
        except RuntimeError as error:
            if "PLAYER_PLACE_NEAR" in str(error):
                placement["refused"] = dict(error=str(error), bsp=call("sim.bsps"),
                                            player=call("sim.view", roots=["player"])["player"].get("0"),
                                            faults=call("hs.faults")["faults"])
                path.write_text(json.dumps(evidence, indent=2) + "\n")
            raise
        call("session.wait", until={"ticks": 15}, timeout_ms=180000)
        landed = sample(label + "_landing")["player"]
        floor(placement, "after", pos)
        if (landed["physics"]["airborne"] or landed["unit"] != first["player"]["unit"]
                or not math.dist(landed["pos"], [*pos[:2], pos[2] - 0.15]) < 0.18):
            raise ValueError(f"{label}: player did not land on sector {sector}")
        ticks -= 15
        call("session.wait", until={"ticks": ticks}, timeout_ms=180000)
        return sample(label)

    def cross(key, label, volume, sector, start, end, ticks, destination, control, tolerance):
        walk = evidence[key] = dict(trigger=label, volume=volume, sector=sector, start=start, end=end)
        floor(walk, "before", end)
        walk["movement"] = walk_transfer(call, start, end, ticks)
        call("session.wait", until={"ticks": 30}, timeout_ms=90000)
        row = sample(label)
        if (row["bsp"]["active"], row["bsp"]["loaded"]) != (destination, destination):
            raise ValueError(f"section {destination} did not activate at switch {volume}")
        floor(walk, "after", end)
        player = row["player"]
        if (walk["movement"]["model"] != case.split(":")[0] or row["control"] != control or row["insertion"] != 1
                or player["unit"] != first["player"]["unit"] or player["physics"]["airborne"]
                or not math.dist(player["pos"][:2], end[:2]) < tolerance
                or not abs(player["pos"][2] - (end[2] - 0.15)) < 0.08):
            raise ValueError(f"lost player or objective control while crossing switch {volume}")
        floor(walk, "contact", [*player["pos"][:2], end[2]])
        return row

    first = sample("handoff")
    if first["control"] != 10 or first["insertion"] != 1 or first["bsp"]["active"] != 0:
        raise ValueError("missing Command Center handoff")
    for name, index in (("command_center_intro_marines", 82), ("cave_a_start_trig", 8),
                        ("cave_a_marine_1", 39), ("highway_a_start_trig", 7)):
        if [v["index"] for v in route["route"] if v["trigger"] == name] != [index]:
            raise ValueError(f"missing or mismatched Crow's Nest wait {name}")
    # Source navigation sectors in 020_base BSP 0, then BSP 1 at Highway A.
    # Start 0.15 above each floor.
    row = place("marines", [-31.074, 45.880, -4.85], 310, sector=153)
    if not any(c.get("script") == "obj_init_set" for c in row["shown"]) or len(row["saves"]) < 2:
        raise ValueError("missing objective or title checkpoint")
    row = place("cave", [-25.484, 43.294, -7.35], 90, sector=231)
    if row["control"] != 20 or row["bsp"]["active"] != 0:
        raise ValueError("Cave A did not hold control before the section change")
    links = [s for s in route.get("switches", []) if s["volume"] == 153]
    if len(links) != 1 or (links[0]["from"], links[0]["to"]) != (0, 1) or not links[0]["centre"]:
        raise ValueError("missing Highway A activation box")

    # PLAYER_PLACE_NEAR excludes the interior of outgoing switches.
    # Start inside Marine wait 39 and prepare 154. Walk south through
    # volume 153 at Y 19.631, on the shared floor before the hallway door.
    start = [-25.0, 20.68, -4.65]
    end = [-25.0, 19.04, -4.65]
    row = place("cave_a_marine_1", start, 30, sector=1537)
    player = row["player"]
    if ((row["bsp"]["active"], row["bsp"]["loaded"]) != (0, 0) or row["control"] != 20
            or row["insertion"] != 1 or player["unit"] != first["player"]["unit"]
            or player["physics"]["airborne"] or not math.dist(player["pos"], [*start[:2], -4.8]) < 0.18):
        raise ValueError("unstable Cave A approach to switch 153")
    row = cross("walk", "activation", 153, 1730, start, end, 24, 1, 20, 0.45)
    row = place("highway", [-46.792, 24.269, -6.65], 90, sector=121)
    if row["checkpoint"]["saving"] or row["checkpoint"]["save_level"]:
        call("session.wait", until={"ticks": 215}, timeout_ms=180000)
        row = sample("highway_settled")
    if ((row["bsp"]["active"], row["bsp"]["loaded"]) != (1, 1) or row["control"] != 30
            or row["player"]["unit"] != first["player"]["unit"] or row["player"]["physics"]["airborne"]
            or len({c["seq"] for r in evidence["samples"] for c in r["saves"]}) < 4):
        raise ValueError("Highway A objective or save requests incomplete")
    # A save requested before a landing sample may commit after it.
    if not any(checkpoint_written(first, r) for r in evidence["samples"][1:]):
        raise ValueError("no new Crow's Nest checkpoint confirmed")
    if ((row["bsp"]["active"], row["bsp"]["loaded"]) != (1, 1) or row["position"] != 0
            or row["checkpoint"]["saving"] or row["checkpoint"]["save_level"]):
        raise ValueError("Highway A did not settle before the Hangar A crossing")


    gates = [
        ("hangar_a_entrance_trig", 145, 243, [-25.862, 3.999, -6.65]),
        ("hangar_a_door_entrance_trig", 3, 1460, [-21.082, 3.998, -6.65]),
        ("hangar_a_var02", 95, 1596, [-13.239, 1.285, -8.65]),
        ("hangar_a_var03", 142, 1713, [-7.917, 6.048, -9.65]),
    ]
    for name, index in [("hangar_a_start_trig", 2), *((name, index) for name, index, _, _ in gates)]:
        if [v["index"] for v in route["route"] if v["trigger"] == name] != [index]:
            raise ValueError(f"missing or mismatched Hangar A wait {name}")
    for volume in (155, 207):
        links = [v for v in route["switches"] if v["volume"] == volume]
        if len(links) != 1 or (links[0]["from"], links[0]["to"]) != (1, 2) or not links[0]["centre"]:
            raise ValueError(f"missing Hangar A activation box {volume}")

    def require_hangar(sampled, position):
        player = sampled["player"]
        if ((sampled["bsp"]["active"], sampled["bsp"]["loaded"]) != (2, 2)
                or sampled["control"] != 40 or sampled["position"] != position or sampled["insertion"] != 1
                or player["physics"]["airborne"] or player["unit"] != first["player"]["unit"]
                or sampled["checkpoint"].get("revert_requested")):
            raise ValueError(f"{sampled['trigger']}: expected live Hangar A control 40 and position {position}")

    def requests(sampled):
        return [c for c in sampled["saves"] if c.get("script") == "020_04_hangar_a"]

    # In source BSP 1 sector 245, start 2 begins at Y -0.270, then
    # commit 155 at Y 0.406. Stay clear of the entrance save in 145.
    start = [-34.23, -0.58, -6.65]
    end = [-34.23, 0.77, -6.65]
    row = place("hangar_approach", start, 30, sector=245)
    player = row["player"]
    if ((row["bsp"]["active"], row["bsp"]["loaded"]) != (1, 1) or row["control"] != 30
            or row["position"] != 0 or row["insertion"] != 1 or requests(row)
            or player["unit"] != first["player"]["unit"] or player["physics"]["airborne"]
            or not math.dist(player["pos"], [*start[:2], -6.8]) < 0.18):
        raise ValueError("unstable Highway A approach to switch 155")
    before = cross("hangar_walk", "hangar_a_start_trig", 155, 245, start, end, 20, 2, 40, 0.30)
    require_hangar(before, 0)
    if requests(before):
        raise ValueError("Hangar A saved before crossing the entrance")

    def check_dispatch(sampled, minimum):
        if sampled["attack_linked"] != before["attack_linked"]:
            raise ValueError("Hangar A attack globals changed during traversal")
        if not sampled["attack_linked"]:
            return
        attack = "020_04_covenant_phantom_attack"
        calls = sampled["attack"]
        ground = [c for c in calls["ai_place"] if c["script"] == "020_04_hangar_a"]
        pilots = [c for c in calls["ai_place"] if c["script"] == attack]
        commands = [c for c in calls["cs_run_command_script"] if c["script"] == attack]
        if len(ground) != 5 or len(pilots) < 2 or len(commands) < minimum:
            raise ValueError("incomplete Hangar A attack dispatch")

    check_dispatch(before, 2)
    for position, (name, _, sector, point) in enumerate(gates):
        row = place(name, point, 60, sector)
        require_hangar(row, position)
        if position == 0:
            saves = requests(row)
            if (len(saves) != 1 or len(row["regroup"]) != 1 or len(row["close"]) != 1
                    or not saves[0]["seq"] < row["regroup"][0]["seq"] < row["close"][0]["seq"]):
                raise ValueError("missing Hangar A entrance save, regroup or hallway closure")
            if not checkpoint_written(before, row):
                call("session.wait", until={"ticks": 215}, timeout_ms=180000)
                row = sample("hangar_settled")
                require_hangar(row, 0)
            if not checkpoint_written(before, row):
                raise ValueError("no new Hangar A entrance checkpoint confirmed")
        if any(c["seq"] != saves[0]["seq"] for c in requests(row)):
            raise ValueError("replayed Hangar A entrance save")
        if position == 1:
            check_dispatch(row, 3)
    frame = call("render.capture")
    shutil.copyfile(frame["path"], captures / (case.split(":")[0] + "-hangar-a.png"))
    print(f"{case}  Hangar A control 40, BSP 2, entrance checkpoint and positions 1–3 confirmed", flush=True)


def warehouse_route(call, case, captures, opening_doors=()):
    """Use loaded trigger shapes. Never issue a manual BSP change or save."""
    route = call("campaign.route")
    centres = {item["trigger"]: item["centre"] for item in route["route"]}
    destination = captures / (case.split(":")[0] + "-warehouse-route.json")
    evidence = dict(case=case, method="controlled placements and five normal-input switch walks",
                    route=route, samples=[])

    evidence["opening_doors"] = opening_doors

    # Each previous objective has a usable approach outside the outgoing
    # switch. The co-op placement routine refuses points inside it. Cross
    # the remaining 2.7 units with the pad, including the Warehouse catwalk.
    # Source BSP sector pairs are 886/892, 445/452, 41/434, 215/401 and
    # 10810/284. The Factory entrance joins BSP 3 to BSP 4 in both slots.
    walks = {
        1: ("tv_wh_11", 6, [-66.24, 28.65, 0.15], [-66.24, 31.35, 0.15]),
        2: ("tv_ta_04", 8, [-49.8, 33.5, -1.35], [-47.1, 33.5, -1.35]),
        3: ("tv_lb_10", 10, [30.7, -9.2, -1.35], [30.7, -11.9, -1.4]),
        4: ("tv_fb_05", 12, [-3.05, -19.5, -1.4], [-5.75, -19.5, -1.4]),
        5: ("tv_la_06", 18, [1.84, -71.0, -4.682], [4.54, -71.0, -4.361]),
    }
    approaches = {name: pos for name, _, pos, _ in walks.values()}

    # Several trigger centres sit in solid leaves, below a floor, or over
    # a deep drop. Use a retained H3 navigation sector inside the same box,
    # raised 0.15 above it. Check the loaded collision before placing.
    # Keep these separate from centres so a missing script wait still fails.
    landings = {
        **approaches,
        "tv_wh_12": [-66.4, 33.55, 0.15],           # BSP 1 sector 383
        "tv_wh_13a": [-62.48, 36.99, -1.35],        # BSP 1 sector 1239
        "tv_enc_warehouse": [-66.933, -17.242, 0.15],  # BSP 1 sector 44
        "tv_lb_01": [-43.76, 17.314, -1.35],           # BSP 3 sector 3684
        "tv_lb_02": [-38.058, 12.836, -1.35],          # BSP 3 sector 3683
        "tv_enc_factory_arm_b": [26.375, -15.966, -1.38],  # BSP 4 sector 230
        "tv_fb_01": [31.521, -15.102, -1.35],          # BSP 4 sector 237
        "tv_fb_03": [10.7, -19.2, -0.35],              # BSP 4 sector 1104
        "tv_la_01a": [-7.922, -40.606, -2.706],        # BSP 5 sector 10643, also LA2
        "tv_la_02": [-7.922, -40.606, -2.706],
        "tv_la_09": [20.208, -79.961, 0.034],          # BSP 5 sector 9192
    }

    def sample(label):
        state = call("sim.view", roots=["player", "at"])
        controls = {g["name"]: g["value"].get("number") for g in call("hs.globals")["globals"]}
        control = controls.get("g_wh_obj_control")
        row = dict(trigger=label, transition=controls.get("g_ta_obj_control"),
                   ship=controls.get("g_fs_obj_control"),
                   factory=controls.get("g_fb_obj_control"), lake_a=controls.get("g_la_obj_control"),
                   lakebed=controls.get("g_lb_obj_control"), player=state["player"].get("0"), at=state["at"],
                   bsp=call("sim.bsps"), control=control,
                   saves=call("hs.calls", builtin="game_save")["calls"],
                   doors=call("hs.calls", builtin="device_set_position_immediate")["calls"],
                   faults=call("hs.faults")["faults"], checkpoint=call("campaign.checkpoint"))
        evidence["samples"].append(row)
        destination.write_text(json.dumps(evidence, indent=2) + "\n")
        if not row["player"] or row["player"].get("health", 0) <= 0 or row["faults"]:
            raise ValueError(f"{label}: no live player or script faults during Warehouse check")
        if (row["bsp"]["count"] != 8 or any(row[k] is None for k in
                ("control", "transition", "lakebed", "factory", "lake_a", "ship"))):
            raise ValueError(f"{label}: incomplete Warehouse route")
        return row

    def place(label, pos):
        if label in landings:
            pos = landings[label]
            flags = 5 if label in approaches else 1
            hit = call("collision.trace", start=pos, delta=[0, 0, -0.4], flags=flags)
            evidence.setdefault("landings", {})[label] = dict(pos=pos, hit=hit)
            destination.write_text(json.dumps(evidence, indent=2) + "\n")
            if not hit["hit_type"] or not 0 <= hit["fraction"] <= 1:
                raise ValueError(f"{label}: missing retained collision floor")
            if label in approaches and abs(hit["fraction"] * 0.4 - 0.15) > 0.03:
                raise ValueError(f"{label}: wrong approach floor")
        try:
            call("sim.state.set", player="player.0", pos=pos)
        except RuntimeError as error:
            evidence["refused"] = dict(label=label, pos=pos, error=str(error))
            destination.write_text(json.dumps(evidence, indent=2) + "\n")
            raise
        call("session.wait", until={"ticks": 60}, timeout_ms=90000)
        return sample(label)

    def crossing(row, start, end, volumes):
        links = [s for s in route.get("switches", []) if (s["from"], s["to"]) == (start, end)]
        if sorted(s["volume"] for s in links) != volumes or any(s["centre"] is None for s in links):
            raise ValueError(f"missing automatic changes from {start} to {end}")
        label = f"automatic change {start} to {end}"
        if start:  # Workertown already walked from 0 to 1.
            name, volume, origin, target = walks[start]
            p = row["player"]
            if ((row["bsp"]["active"], row["bsp"]["loaded"]) != (start, start)
                    or not p.get("unit") or p["physics"]["airborne"]
                    or not math.dist(p["pos"], [*origin[:2], origin[2] - 0.15]) <= 0.35):
                raise ValueError(f"{label}: unstable approach at {name}")
            leg = evidence.setdefault("walks", {})[name] = dict(volume=volume, origin=origin, target=target)

            def floor(key):
                hit = leg[key] = call("collision.trace", start=target, delta=[0, 0, -0.4], flags=5)
                if not hit["hit_type"] or not abs(hit["fraction"] * 0.4 - 0.15) <= 0.03:
                    raise ValueError(f"{label}: wrong {key} floor")
                return target[2] - hit["fraction"] * 0.4

            try:
                surface = floor("before")
                movement = leg["movement"] = walk_transfer(call, origin, target, 38)
                if movement["model"] != case.split(":")[0]:
                    raise ValueError(f"{label}: wrong movement model")
                call("session.wait", until={"ticks": 30}, timeout_ms=90000)
                row = sample(f"switch_{start}_{end}")
                player = row["player"]
                if ((row["bsp"]["active"], row["bsp"]["loaded"]) != (end, end)
                        or player.get("unit") != p["unit"] or player["physics"]["airborne"]
                        or not math.dist(player["pos"][:2], target[:2]) <= 0.55
                        or not abs(floor("after") - surface) <= 0.03
                        or not abs(player["pos"][2] - surface) <= 0.2):
                    raise ValueError(f"{label}: lost player, retained floor or destination structure")
            except (RuntimeError, ValueError, KeyError, subprocess.TimeoutExpired) as error:
                leg["error"] = str(error)
                raise
            finally:
                destination.write_text(json.dumps(evidence, indent=2) + "\n")
        if (row["bsp"]["active"], row["bsp"]["loaded"]) != (end, end):
            raise ValueError(f"{label} stalled")
        return row

    before = sample("workertown")
    row = crossing(before, 0, 1, [3, 4])
    for name in ("tv_enc_warehouse", "tv_wh_01"):
        if name not in centres:
            raise ValueError(f"script route lacks {name}")
        if row["control"] < 1:
            row = place(name, centres[name])
    if row["checkpoint"]["saving"] or row["checkpoint"]["save_level"]:
        call("session.wait", until={"ticks": 215}, timeout_ms=180000)
        row = sample("warehouse_settled")
    if row["control"] < 1 or not checkpoint_written(before, row):
        raise ValueError("no new Warehouse checkpoint confirmed")
    # The trace ring is bounded and earlier phases can expire between
    # placements. Use sequence IDs to count each recorded command once.
    def calls(key, script):
        records = [c for sample in evidence["samples"] for c in sample[key]]
        if key == "doors":
            records.extend(opening_doors)
        return {c["seq"]: c for c in records if c.get("script") == script}

    if len(calls("doors", "gs_lock_doors")) < 4:
        raise ValueError("Warehouse door commands incomplete")
    def advance(row, key, name, target):
        # Shared trigger space may advance two gates on one placement.
        if row[key] is None or name not in centres:
            raise ValueError(f"missing objective or script wait at {name}")
        if row[key] < target or name in approaches:
            row = place(name, centres[name])
        if row[key] < target:
            raise ValueError(f"{name}: objective stalled at {row[key]}")
        if row["checkpoint"]["saving"] or row["checkpoint"]["save_level"]:
            call("session.wait", until={"ticks": 215}, timeout_ms=180000)
            row = sample(name + "_settled")
            if row[key] < target:
                raise ValueError(f"{name}: objective lost after save")
        return row

    for n in range(2, 14):
        if n == 12:
            row = crossing(row, 1, 2, [5, 6])
        if n == 13 and "tv_wh_13b" not in centres:
            raise ValueError("missing the alternate Warehouse exit")
        row = advance(row, "control", f"tv_wh_{n:02}" + ("a" if n == 13 else ""), n)
    initial_calls = {c["seq"] for c in before["saves"]}
    requests = set(calls("saves", "enc_warehouse")) - initial_calls
    if len(requests) < 8:
        raise ValueError(f"only {len(requests)} of eight Warehouse save requests")
    if len(calls("doors", "gs_lock_doors")) < 7:
        raise ValueError("retirement door commands incomplete")
    before_lake = row
    previous = 2
    for n in range(1, 8):
        if n == 5:
            row = crossing(row, 2, 3, [7, 8])
        row = advance(row, "transition", f"tv_ta_{n:02}", n)
        # The second commit box overlaps TA5 through TA7. The encounter
        # wake and the automatic section switch are independent.
        active = row["bsp"]["active"]
        if active not in (2, 3) or row["bsp"]["loaded"] != active or active < previous:
            raise ValueError("Transition A lost its destination structure")
        previous = active
    doors = calls("doors", "gs_lock_doors")
    if len(doors) < 12:
        raise ValueError("Lakebed B door commands incomplete")
    for seq, value in zip(sorted(doors)[-5:], (0, 0, 1, 0.85, 0)):
        args = doors[seq].get("args", [])
        if (len(args) != 2 or str(args[0]).lower() in ("none", "0xffffffff", "-1")
                or not math.isclose(float(args[1]), value, abs_tol=1e-5)):
            raise ValueError(f"Lakebed B door command {seq} has invalid operands {args}")
    if "tv_enc_lakebed_b" not in centres:
        raise ValueError("missing Lakebed B encounter trigger")
    if not calls("saves", "enc_lakebed_b"):
        row = place("tv_enc_lakebed_b", centres["tv_enc_lakebed_b"])
    if not calls("saves", "enc_lakebed_b"):
        raise ValueError("missing Lakebed B entry save")
    for n in range(1, 11):
        row = advance(row, "lakebed", f"tv_lb_{n:02}", n)
        if (row["bsp"]["active"], row["bsp"]["loaded"]) != (3, 3):
            raise ValueError("Lakebed B lost its destination structure")
    if len(calls("saves", "enc_lakebed_b")) != 7:
        raise ValueError("expected seven Lakebed B save requests")
    if not any(checkpoint_written(before_lake, r) for r in evidence["samples"]
               if any(c.get("script") == "enc_lakebed_b" for c in r["saves"])):
        raise ValueError("no new Lakebed B checkpoint confirmed")
    # The landing can already satisfy the first Factory save.
    before_factory = row
    row = crossing(row, 3, 4, [9, 10])
    if "tv_enc_factory_arm_b" not in centres:
        raise ValueError("missing Factory Arm B entrance")
    if row["factory"] == 0:
        row = place("tv_enc_factory_arm_b", centres["tv_enc_factory_arm_b"])
    previous = 4
    for n in range(1, 8):
        if n == 6:
            row = crossing(row, 4, 5, list(range(11, 18)))
        row = advance(row, "factory", f"tv_fb_{n:02}", n)
        # The centre of FB6 and FB7 also lies in commit volume 12.
        active = row["bsp"]["active"]
        if active not in (4, 5) or row["bsp"]["loaded"] != active or active < previous:
            raise ValueError("Factory Arm B lost its destination structure")
        previous = active
    if len(calls("saves", "enc_factory_arm_b")) != 7:
        raise ValueError("expected seven Factory Arm B save requests")
    if not any(checkpoint_written(before_factory, r) for r in evidence["samples"]
               if any(c.get("script") == "enc_factory_arm_b" for c in r["saves"])):
        raise ValueError("no new Factory Arm B checkpoint confirmed")
    doors = calls("doors", "gs_lock_doors")
    if len(doors) < 17:
        raise ValueError("Factory Arm B and Lakebed A door commands incomplete")
    for seq, value in zip(sorted(doors)[-5:], (0, 0.85, 0, 0, 0.65)):
        args = doors[seq].get("args", [])
        if (len(args) != 2 or str(args[0]).lower() in ("none", "0xffffffff", "-1")
                or not math.isclose(float(args[1]), value, abs_tol=1e-5)):
            raise ValueError(f"Factory Arm B or Lakebed A door command {seq} has invalid operands {args}")
    for name in ("tv_enc_lakebed_a_01", "tv_enc_lakebed_a_02", "tv_la_01a", "tv_la_01b", "tv_la_01c"):
        if name not in centres:
            raise ValueError(f"missing Lakebed A trigger {name}")
    if row["lake_a"] == 0:
        row = place("tv_enc_lakebed_a_01", centres["tv_enc_lakebed_a_01"])
    previous = 5
    for n in range(1, 10):
        if n == 7:
            row = crossing(row, 5, 6, [18])
        row = advance(row, "lake_a", "tv_la_01a" if n == 1 else f"tv_la_{n:02}", n)
        # LA7, LA8 and LA9 overlap volume 18 on the Lakebed side of the seam.
        active = row["bsp"]["active"]
        if active < previous or active > (5 if n < 7 else 6) or row["bsp"]["loaded"] != active:
            raise ValueError("Lakebed A lost its destination structure")
        previous = active
    for name in ("sc_la_mid_save01", "sc_la_mid_save02"):
        if len(calls("saves", name)) != 1:
            raise ValueError(f"{name} did not issue one safety-gated save")
    # The two Floodship sections share one crossing. Do not move the
    # player to a synthetic cluster trigger or advance the script by hand.
    internal = sorted((s["volume"], s["from"], s["to"], s.get("clusters"))
                      for s in route["switches"] if s["from"] in (6, 7))
    if internal != [(121, 7, 6, [0, 3]), (122, 6, 7, [3, 5])]:
        raise ValueError(f"unexpected Floodship cluster switches {internal}")
    # BSP 6 surface 4636 lies in volume 90 and in both slots'
    # shared corridor. The engine must switch to the complete ship there.
    before_ship = row
    if row["ship"] != 0:
        raise ValueError("Floodship dispatched before the entrance")
    if "tv_enc_floodship" not in centres:
        raise ValueError("missing tv_enc_floodship")
    centres["tv_enc_floodship"] = [22.6468, -81.2, -4.10]
    row = advance(row, "ship", "tv_enc_floodship", 1)
    if (row["bsp"]["active"], row["bsp"]["loaded"]) != (7, 7):
        raise ValueError("Floodship did not load the complete ship")
    doors = calls("doors", "gs_lock_doors")
    last = doors[max(doors)].get("args", [])
    if (len(doors) != 18 or len(last) != 2
            or str(last[0]).lower() in ("none", "0xffffffff", "-1")
            or not math.isclose(float(last[1]), 0.0, abs_tol=1e-5)):
        raise ValueError("missing final Floodship door closure")
    if len(calls("saves", "enc_floodship")) != 1 or not checkpoint_written(before_ship, row):
        raise ValueError("no new Floodship checkpoint confirmed")
    print(f"{case}  Warehouse 13, Transition A 7, Lakebed B 10, Factory Arm B 7, "
          "Lakebed A 9, Floodship entry checkpoint and 18 door commands", flush=True)


def walk_transfer(call, start, end, ticks):
    """Walk from a settled approach using normal forward input, then brake."""
    length = math.dist(start[:2], end[:2])
    if not math.isfinite(length) or length < 0.5:
        raise ValueError("invalid transfer walk")
    facing = [(b - a) / length for a, b in zip(start[:2], end[:2])] + [0.0]
    call("sim.state.set", player="player.0", facing=facing)
    steps = [{"ticks": 5}, {"left": [0, 1], "ticks": ticks}, {"ticks": 30}]
    report = call("probe.move", player=0, ticks=ticks + 35, steps=steps)
    positions = [row["position"] for row in [report["initial"], *report["ticks"]]]
    if (len(positions) != ticks + 36 or any(not math.isfinite(v) for p in positions for v in p)
            or math.dist(positions[0][:2], start[:2]) > 0.35
            or math.dist(positions[-1][:2], end[:2]) > max(0.45, length * 0.20)):
        raise ValueError(f"transfer walk missed its landing: {positions[0]} to {positions[-1]}")
    return report


def retained_crossings(call, case, captures, mission, counts):
    """Record the surface below each placement before and after the engine switches."""
    route = call("campaign.route")
    destination = captures / (case.split(":")[0] + f"-{mission}-route.json")
    evidence = dict(case=case, method="controlled placements over shared floors", route=route, samples=[])

    def save():
        destination.write_text(json.dumps(evidence, indent=2) + "\n")

    def active():
        bsp = call("sim.bsps")
        if bsp["count"] not in counts or bsp["active"] != bsp["loaded"]:
            raise ValueError(f"unsettled {mission} structures: {bsp}")
        return bsp["active"]

    def floor(pos):
        # A ray through both collision trees must reach the same surface
        # height. Surface indices can change when the next zone loads.
        start = [pos[0], pos[1], pos[2] + 0.5]
        hit = call("collision.trace", start=start, delta=[0, 0, -1], flags=1)
        if not hit["hit_type"] or not 0 <= hit["fraction"] <= 1:
            raise ValueError(f"missing {mission} floor below {pos}")
        return start[2] - hit["fraction"]

    def crossing(label, pos, targets, *, sector=None, walk=None):
        sample = dict(label=label, pos=pos, start=active())
        if sector is not None:
            sample["sector"] = sector
        evidence["samples"].append(sample)
        save()
        if sample["start"] not in targets:
            raise ValueError(f"{label}: unexpected origin")
        sample["before"] = floor(pos)
        save()

        def place(point):
            try:
                call("sim.state.set", player="player.0", pos=point)
            except RuntimeError as error:
                if "PLAYER_PLACE_NEAR" in str(error):
                    sample["refused"] = dict(pos=point, error=str(error), bsp=call("sim.bsps"),
                                             player=call("sim.view", roots=["player"])["player"].get("0"),
                                             faults=call("hs.faults")["faults"])
                    save()
                raise

        if walk:
            # The co-op placement routine rejects the interior of an
            # outgoing BSP switch (0x14e61c). Enter on foot and prove the
            # transfer before sampling the original objective farther in.
            approach_sector, start, end, ticks = walk
            prior = evidence["samples"][-2]["player"]["unit"]
            leg = sample["walk"] = dict(sector=approach_sector, approach=start, landing=end)
            leg.update(origin_floor=floor(start), before=floor(end))
            save()
            if (abs(leg["origin_floor"] - (start[2] - 0.15)) > 0.01
                    or abs(leg["before"] - (end[2] - 0.15)) > 0.01):
                raise ValueError(f"{label}: unexpected transfer floor")
            place(start)
            call("session.wait", until={"ticks": 30}, timeout_ms=90000)
            leg["start"] = active()
            leg["from_player"] = p = call("sim.view", roots=["player"])["player"].get("0")
            leg["faults"] = call("hs.faults")["faults"]
            save()
            if (leg["start"] != sample["start"] or leg["faults"] or not p or p.get("unit") != prior
                    or p["health"] <= 0 or p["physics"]["airborne"]
                    or math.dist(p["pos"], [*start[:2], leg["origin_floor"]]) > 0.35):
                raise ValueError(f"{label}: unstable transfer approach")
            leg["probe"] = walk_transfer(call, start, end, ticks)
            save()
            call("session.wait", until={"ticks": 30}, timeout_ms=90000)
            leg["end"] = active()
            leg["to_player"] = p = call("sim.view", roots=["player"])["player"].get("0")
            leg["faults"] = call("hs.faults")["faults"]
            save()
            if (leg["probe"]["model"] != case.split(":")[0] or leg["end"] not in targets[leg["start"]]
                    or leg["faults"] or not p or p.get("unit") != prior or p["health"] <= 0
                    or p["physics"]["airborne"] or math.dist(p["pos"][:2], end[:2]) > 0.45):
                raise ValueError(f"{label}: failed automatic walk transfer")
            leg.update(after=floor(end), contact=floor(p["pos"]))
            save()
            if abs(leg["before"] - leg["after"]) > 0.01 or abs(p["pos"][2] - leg["contact"]) > 0.08:
                raise ValueError(f"{label}: transfer floor changed or contact lost")
        place(pos)
        call("session.wait", until={"ticks": 60}, timeout_ms=90000)
        sample["end"] = active()
        sample["player"] = player = call("sim.view", roots=["player"])["player"].get("0")
        sample["faults"] = call("hs.faults")["faults"]
        save()
        if sample["end"] not in targets[sample["start"]]:
            raise ValueError(f"{label}: wrong destination partition")
        sample["after"] = floor(pos)
        save()
        if abs(sample["before"] - sample["after"]) > 0.01:
            raise ValueError(f"{label}: floor changed under player")
        if (sample["faults"] or not player or player["health"] <= 0 or player["physics"]["airborne"]
                or (walk and player.get("unit") != prior)
                or math.dist(player["pos"], [pos[0], pos[1], sample["after"]]) > 0.35):
            raise ValueError(f"{label}: failed to settle on retained ground")
        frame = call("render.capture")["path"]
        shutil.copyfile(frame, captures / (case.split(":")[0] + f"-{mission}-" + label + ".png"))
        return sample, save

    save()
    return route, crossing


def grunt_camp(call, crossing, alternate):
    # Sector centres from BSP 3 which do not cross any automatic change.
    # The last alternative also lies in 06a, after 06c has already fired.
    gates = [
        ("tv_enc_grunt_camp", [-50.190, 94.486, 9.502], None),
        ("tv_gc_ini_01", [-49.537, 93.264, 4.980], None),
        ("tv_gc_01", [-55.498, 73.628, 2.209], 1),
        ("tv_gc_03", [-46.272, 63.224, 1.860], 3) if alternate else
        ("tv_gc_02", [-36.652, 84.864, 3.241], 2),
        ("tv_gc_05", [-34.644, 63.211, 0.873], 5) if alternate else
        ("tv_gc_04", [-32.331, 71.170, 0.552], 4),
        ("tv_gc_06c", [-47.786, 58.816, 4.531], 6) if alternate else
        ("tv_gc_06a", [-22.001, 53.748, 7.766], 6),
        ("tv_gc_07b", [-29.563, 52.782, 4.319], 7) if alternate else
        ("tv_gc_07a", [-46.158, 58.879, 4.198], 7),
    ]
    for label, pos, expected in gates:
        row, save = crossing(label, pos, {3: (3,)})
        row["control"] = next((g["value"]["number"] for g in call("hs.globals")["globals"]
                               if g["name"] == "g_gc_obj_control"), None)
        row["saves"] = call("hs.calls", builtin="game_save")["calls"]
        row["checkpoint"] = call("campaign.checkpoint")
        row["camp_actors"] = {s["name"]: s["actors"] for s in call("sim.ai.squads")["squads"]
                              if s["name"].startswith("sq_gc_")}
        save()
        if row["control"] is None or (expected is not None and row["control"] != expected):
            raise ValueError(f"{label}: unexpected camp objective {row['control']}")
        if label == "tv_enc_grunt_camp":
            for squad in ("sq_gc_grunt_01", "sq_gc_grunt_02", "sq_gc_grunt_03"):
                if not row["camp_actors"].get(squad):
                    raise ValueError(f"{label}: no living actors in {squad}")


# Navigation sector centres on Path A (BSP 4) and Substation (BSP 5).
# The last two pairs of Substation volumes overlap on walkable ground.
# One placement advances both, so require the second value each time.
PATH_A = [
    (0, [-49.289, 58.611, 4.261]),
    (1, [-51.375, 60.436, 3.475]),
    (2, [-48.110, 51.593, 3.967]),
    (3, [-62.234, 44.603, 4.470]),
    (4, [-68.113, 51.741, 5.276]),
    (5, [-77.601, 53.103, 3.640]),
    (6, [-84.032, 47.483, 5.439]),
    (7, [-79.639, 39.149, 5.366]),
    (8, [-70.302, 44.457, 2.934]),
    (9, [-66.109, 42.759, 3.822]),
]
SUBSTATION = [
    (0, [-58.204, 37.450, 6.948]),
    (1, [-43.921, 31.022, 4.129]),
    (2, [-52.910, 7.476, 2.202]),
    (3, [-38.435, 25.399, 3.191]),
    (4, [-35.023, 22.433, 3.864]),
    (5, [-31.868, 15.554, -0.532]),
    (6, [-21.503, 27.420, 1.791]),
    (8, [-9.953, 18.344, 1.547]),
    (10, [-9.463, 9.707, 0.874]),
]


# BSP 6 sectors 135, 65, 5, 43, 9, 7, 20 and 26. The switch at
# volume 17 also touches objective 6. Probe it after that objective.
PATH_B = [
    (0, [1.010, 16.461, 1.345]),
    (1, [8.802, 21.168, 5.359]),
    (2, [-1.642, 31.240, 2.873]),
    (3, [-2.307, 38.708, 1.537]),
    (4, [-7.102, 39.582, 2.660]),
    (5, [-7.569, 49.231, 1.661]),
    (6, [-0.482, 65.102, -0.929]),
    (7, [11.741, 60.237, 1.216]),
]


def check_path_b_pools(row):
    for low, high in ((2, 9), (10, 16)):
        pool = [f"sq_pb_jackal_{i:02}" for i in range(low, high + 1)]
        if not any(live and key.removesuffix("_heroic") in pool for key, live in row["actors"].items()):
            raise ValueError(f"Path B has no living Jackals from pool {low}–{high}")


def sierra_encounter(call, crossing, prefix, slot, gates, waves):
    control = f"g_{prefix}_obj_control"
    for expected, pos in gates:
        label = f"tv_{prefix}_{expected:02}" if expected else (
            {"pa": "tv_enc_path_a", "ss": "tv_enc_substation", "pb": "tv_enc_path_b"}[prefix])
        row, save = crossing(label, pos, {slot: (slot,)})
        row["control"] = next((g["value"]["number"] for g in call("hs.globals")["globals"]
                               if g["name"] == control), None)
        row["saves"] = call("hs.calls", builtin="game_save")["calls"]
        row["checkpoint"] = call("campaign.checkpoint")
        squads = call("sim.ai.squads")["squads"]
        row["actors"] = {s["name"]: s["actors"] for s in squads
                         if s["name"].startswith(f"sq_{prefix}_")}
        save()
        if row["control"] != expected:
            raise ValueError(f"{label}: expected {control}={expected}, got {row['control']}")
        if prefix == "pb" and expected == 0:
            check_path_b_pools(row)
        for squad in waves.get(expected, ()):
            # An authored squad may split into difficulty-specific H2 fireteams.
            if not any(live and (key == squad or key.startswith(squad + "_ft"))
                       for key, live in row["actors"].items()):
                raise ValueError(f"{label}: no living actors in {squad}")


def sierra_dam(call, case, captures, alternate, *, camp=False, station=False, path_b=False):
    """Probe either set of late automatic triggers from the opening spawn."""
    route, crossing = retained_crossings(call, case, captures,
                                         "sierra-alt" if alternate else "sierra-dam", (9,))
    # Disc navigation sector centres, raised 0.15. Each sector belongs to
    # a structure shared by both sides of the corresponding switch.
    gates = [
        (2, [-41.373, 151.308, 10.082]),
        (4, [-79.523, 93.657, 7.458]),
        (7, [-41.736, 90.660, 10.368]),
        (11, [-65.070, 51.374, 4.960]),
        (13, [-53.587, 34.413, 6.938]),
        (17, [-7.823, 65.666, 1.914]),
        (162, [48.483, 46.053, 4.327]) if alternate else (19, [40.718, 49.594, -2.962]),
        (22, [84.500, 16.319, -15.455]) if alternate else (21, [79.885, 50.546, -13.942]),
    ]
    expected = [(volume, origin, origin + 1)
                for origin, volumes in enumerate(((2,), (4,), (7,), (11,), (13,), (17,), (19, 162), (21, 22)))
                for volume in volumes]
    changes = [(s["volume"], s["from"], s["to"]) for s in route["switches"]]
    if sorted(changes) != sorted(expected):
        raise ValueError(f"unexpected Sierra switches: {changes}")
    for origin, (volume, pos) in enumerate(gates):
        crossing(f"volume-{volume}", pos, {origin: (origin + 1,)})
        if (camp or station) and volume == 7:
            grunt_camp(call, crossing, alternate)
        if station and volume == 11:
            sierra_encounter(call, crossing, "pa", 4, PATH_A,
                             {0: ("sq_pa_cov_01",), 3: ("sq_pa_cov_02",)})
        if station and volume == 13:
            sierra_encounter(call, crossing, "ss", 5, SUBSTATION,
                             {0: ("sq_ss_cov_01", "sq_ss_cov_02", "sq_ss_cov_03"),
                              4: ("sq_ss_cov_04", "sq_ss_cov_05")})
            if path_b:
                sierra_encounter(call, crossing, "pb", 5, PATH_B[:-1], {})
        if path_b and volume == 17:
            sierra_encounter(call, crossing, "pb", 6, PATH_B[-1:], {})
    print(f"{case}  Sierra 117 ground checks reached the dam via volume {gates[-1][0]}", flush=True)


# (script gate or crossing, source BSP, navigation sector, floor + 0.15, from, to).
# The last cavern gates overlap the first commit boxes. Enter the next
# member in each paired zone before testing the next transfer.
TSAVO_STEPS = (
    ("tv_elev_oc1", 0, 0, [241.590, -169.371, -13.093], 0, 0),
    ("tv_elev_oc2", 0, 51, [234.773, -171.378, -12.850], 0, 0),
    ("tv_elev_oc3", 0, 20, [225.056, -166.988, -12.850], 0, 0),
    ("tv_cav_oc1", 1, 2151, [212.782, -164.978, -12.850], 0, 0),
    ("tv_cav_oc2", 1, 267, [189.321, -176.004, -13.274], 0, 0),
    ("tv_cav_oc3", 1, 273, [155.213, -180.993, -18.820], 0, 0),
    ("tv_cav_oc4", 1, 828, [161.774, -217.973, -28.056], 0, 0),
    ("tv_cav_oc5", 1, 1244, [159.763, -237.454, -24.635], 0, 0),
    ("tv_cav_oc6", 1, 2012, [178.864, -261.984, -26.984], 0, 0),
    ("tv_cav_oc7", 1, 2104, [170.566, -274.515, -27.956], 0, 1),
    ("tv_cav_oc8", 1, 731, [148.087, -278.691, -27.142], 1, 1),
    ("bc_seam", 2, 1908, [130.103, -281.289, -27.181], 1, 2),
    ("cd", 2, 2881, [-18.639, -201.215, -1.446], 2, 3),
    ("cd_seam", 3, 1271, [-0.901, -157.626, 0.891], 3, 4),
    ("de", 3, 67, [84.097, -55.524, -2.834], 4, 5),
)


# Outside approach sector, approach and landing at floor + 0.15, forward ticks.
# Cross the edges of volumes 1, 2 and 4 on the retained member of each zone.
TSAVO_WALKS = {
    "tv_cav_oc7": (1388, [170.927, -268.105, -27.096], [170.927, -269.345, -27.463], 18),
    "cd": (445, [18.752, -188.989, -4.075], [17.620, -188.483, -4.065], 18),
    "de": (1112, [63.299, -42.516, -2.499], [64.527, -42.342, -2.582], 18),
}


def tsavo_route(call, case, captures):
    """Exercise the scripted opening and the three forward zone changes on foot."""
    route, crossing = retained_crossings(call, case, captures, "tsavo", (7,))
    transfers = sorted((s["volume"], s["from"], s["to"], s.get("clusters"))
                       for s in route["switches"] if s["centre"] is not None)
    expected = [(v, 0, 1, [2, 8]) for v in (0, 1)]
    expected += [(v, origin, 3, [6, 13]) for v in (2, 3) for origin in (1, 2)]
    expected += [(4, origin, 5, [7, 23]) for origin in (3, 4)]
    pairs = sorted((s["from"], s["to"]) for s in route["switches"]
                   if s["centre"] is None and s.get("clusters"))
    if transfers != expected or pairs != [(1, 2), (2, 1), (3, 4), (4, 3), (5, 6), (6, 5)]:
        raise ValueError("incomplete Tsavo automatic switches")
    waits = {item["trigger"] for item in route["route"]}
    previous = None
    for label, bsp, sector, pos, start, end in TSAVO_STEPS:
        if label.startswith("tv_") and label not in waits:
            raise ValueError(f"missing Tsavo script wait {label}")
        row, save = crossing(label, pos, {start: (end,)}, sector=sector, walk=TSAVO_WALKS.get(label))
        row.update(source_bsp=bsp)
        save()
        if abs(row["before"] - (row["pos"][2] - 0.15)) > 0.01:
            raise ValueError(f"{label}: unexpected Tsavo floor")
        if not label.startswith("tv_"):
            continue
        if label == "tv_elev_oc3":
            # Remain outside tv_elev_nokill for the lineup and button
            # delays. The title's independent save must settle before OC1.
            call("session.wait", until={"ticks": 300}, timeout_ms=220000)
            row["button"] = call("hs.calls", script="sc_elevator_start", builtin="device_set_power")["calls"]
        controls = {g["name"]: g["value"].get("number") for g in call("hs.globals")["globals"]}
        row.update(insertion=controls.get("s_insertion_index"), elevator=controls.get("s_elevator_obj_control"),
                   cavern=controls.get("s_cavern_obj_control"), saves=call("hs.calls", builtin="game_save")["calls"],
                   checkpoint=call("campaign.checkpoint"))
        if row["checkpoint"]["saving"] or row["checkpoint"]["save_level"]:
            call("session.wait", until={"ticks": 215}, timeout_ms=180000)
            row["checkpoint"] = call("campaign.checkpoint")
        save()
        n = int(label[-1])
        goal = (n, 0) if label.startswith("tv_elev") else (3, n)
        if row["insertion"] != 1 or (row["elevator"], row["cavern"]) != goal:
            raise ValueError(f"{label}: unexpected Tsavo objective")
        if label == "tv_elev_oc1" and not any(c["script"] == "sc_elevator_start" for c in row["saves"]):
            raise ValueError("missing Tsavo elevator save request")
        if label == "tv_elev_oc3" and (not row["button"] or row["checkpoint"]["saving"]
                                       or row["checkpoint"]["save_level"]):
            raise ValueError("Tsavo entrance or checkpoint did not settle")
        if label in ("tv_cav_oc1", "tv_cav_oc5"):
            prior = {c["seq"] for c in previous["saves"]}
            requested = any(c["script"] == "sc_cavern_start" and c["seq"] not in prior for c in row["saves"])
            if not requested or not checkpoint_written(previous, row):
                raise ValueError(f"{label}: no new Tsavo cavern checkpoint")
        previous = row
    print(f"{case}  Tsavo opening controls, cavern checkpoints and transfers through de confirmed", flush=True)


def covenant_route(call, case, captures):
    """Test the two automatic changes on retained ground, without selecting a BSP."""
    route, crossing = retained_crossings(call, case, captures, "covenant", range(6, 17))
    changes = sorted((s["volume"], s["from"], s["to"]) for s in route["switches"]
                     if s["volume"] in (1, 170, 213))
    if changes != [(1, 2, 4), (1, 3, 4), (170, 0, 2), (170, 1, 3), (213, 0, 2), (213, 1, 3)]:
        raise ValueError("incomplete beach or tower changes")
    upper = [s["to"] for s in route["switches"] if s["volume"] == 171 and s["from"] == 4]
    if len(upper) != 1 or not 5 <= upper[0] < call("sim.bsps")["count"]:
        raise ValueError("missing upper tower destination")
    # Use 0.15 above sector 229 on BSP 0, then enter the shared collision
    # strip (cluster 2, sector 1535 of BSP 2) before approaching sector 0.
    # A direct jump to the tower can miss the internal partition switch.
    crossing("beach", [-202.407, 107.969, 13.597], {0: (2,)})
    crossing("approach", [-192.959, 36.17, 43.700], {2: (2, 3)})
    crossing("tower", [-183.787, 21.537, 26.201], {2: (4,), 3: (4,)})
    print(f"{case}  Beach and first tower activated with retained ground", flush=True)


def floodgate_exit(call, case, captures):
    """Operate the live control and follow the game's own next-level request."""
    sandbox = case.split(":")[0]
    path = captures / (sandbox + "-floodgate-exit.json")
    ending = "050_floodvoi_mission_won"
    evidence = dict(case=case)

    def save():
        path.write_text(json.dumps(evidence, indent=2) + "\n")

    # Disc BSP 6 surface 632 faces the beacon. Approach from its northeast
    # edge at standing eye height and let the normal interaction search run.
    controls = call("world.query", kind=["control"], tag="050_floodvoi_invisible_switch")
    evidence["controls"] = controls
    save()
    if controls["total"] != 1:
        raise ValueError("expected exactly one live Cortana switch")
    switch = controls["objects"][0]
    pos = [1.1, -102.9, -15.31]
    eye = [pos[0], pos[1], pos[2] + 0.65]
    distance = math.dist(eye, switch["pos"])
    if not 0.1 < distance < 1.25:
        raise ValueError("Cortana switch outside the approach")
    facing = [(v - origin) / distance for v, origin in zip(switch["pos"], eye)]
    call("sim.state.set", player="player.0", pos=pos, facing=facing)
    call("session.wait", until={"ticks": 45}, timeout_ms=90000)
    interaction = call("sim.interaction")
    evidence["interaction"] = interaction
    before = call("hs.calls", script=ending, builtin="device_group_get", limit=1)
    evidence["before"] = before
    save()
    record = interaction.get("record") or {}
    if record.get("kind") != 3 or "control." + record["object"][2:].lower() != switch["id"].lower():
        raise ValueError("player cannot interact with the Cortana switch")
    if not before["calls"] or before["calls"][0].get("result") != {"type": "real", "value": 0}:
        raise ValueError("Cortana device group not waiting at zero")
    shutil.copyfile(call("render.capture")["path"], captures / (sandbox + "-floodship.png"))
    try:
        pad = call("input.pad", player=0, steps=[dict(buttons=["x"], ticks=45)])
        if not pad["open"]:
            raise ValueError("player zero has no open pad")
        # The script waits 53 ticks after activation. Read its calls before
        # the end countdown expires and the next map clears the call ring.
        call("session.wait", until={"ticks": 115}, timeout_ms=180000)
    finally:
        call("input.release", player=0)
    calls = call("hs.calls", script=ending, since=before["next"])["calls"]
    evidence["ending"] = calls
    evidence["faults"] = call("hs.faults")["faults"]
    save()
    activated = [c for c in calls if c["builtin"] == "device_group_get"
                 and (c.get("result") or {}).get("type") == "real"
                 and c["result"]["value"] > 0]
    won = [c for c in calls if c["builtin"] == "game_won"]
    if not activated or len(won) != 1 or won[0]["seq"] <= activated[0]["seq"] or evidence["faults"]:
        raise ValueError("Cortana switch did not lead to a clean game_won")
    entered = call("session.wait", until={"phase": "gameplay", "map": "070_waste", "map_ticks": 150},
                   timeout_ms=400000)["at"]
    evidence["arrival"] = entered
    save()
    if entered["mode"] != "campaign":
        raise ValueError("The Ark did not open in campaign mode")
    scenario = check_scenario(call, "halo3/070_waste", entered["map"])
    info = capture(call, sandbox + ":halo3/070_waste", scenario)
    evidence["ark"] = info
    save()
    if info["player"].get("health", 0) <= 0:
        raise ValueError("no live player after Floodgate")
    check_loadout(scenario, True, info["player"])
    info["player_biped"] = check_player_biped(call, info["unit"], sandbox)
    shutil.copyfile(info["frame"]["path"], captures / (sandbox + "-ark-arrival.png"))
    save()
    print(f"{case}  Cortana switch activated, game_won and The Ark loaded with {sandbox}", flush=True)


# Source navigation sector centres. The landing-zone middle overlaps cave 0,
# so enter the cave separately first to exercise the wait on LZ progress 30.
# Trigger index, expected LZ and Bowl controls, position, rebuilt zone_0 floor.
ARK_GATES = (
    (136, 10, 0, (119.091, 362.639, 17.245), 17.0948),
    (139, 10, 10, (109.716, 362.337, 17.296), 17.1262),
    (137, 20, 10, (104.379, 367.746, 17.290), 17.1402),
    (274, 30, 10, (91.449, 372.079, 16.681), 16.5031),
    (275, 40, 10, (85.800, 371.801, 17.482), 17.3242),
    (138, 40, 20, (75.629, 361.606, 17.759), 17.6089),
    (140, 40, 30, (74.397, 347.327, 19.192), 19.0425),
    (273, 40, 32, (64.068, 350.898, 19.565), 19.4399),
    (215, 40, 35, (67.658, 364.258, 18.198), 18.0478),
    (141, 40, 40, (59.557, 355.374, 18.117), 17.9670),
)

# game.load defaults to Normal. The second sniper is Heroic and Legendary only.
ARK_ROWS = (
    ("cov_b1_ini", 5, 5), ("cov_b1_ini_grunts_0", 5, 3),
    ("cov_b1_ini_brutes_0", 2, 2), ("cov_b1_ini_jackals_0", 2, 2),
    ("cov_b1_ini_jackals_1", 2, 2), ("cov_b1_ini_jackals_2", 1, 1),
    ("cov_b1_ini_jackals_2_ft1", 1, 0), ("cov_b1_watchtower", 2, 2),
)


def ark_flights(events):
    """Require independent successful bindings and live playback at touchdown."""
    units = set()
    for i, delay in enumerate((570, 690)):
        script = f"cs_lz_pelican_{i}_landing"
        calls = [c for c in events if c["script"] == script]
        starts = [c for c in calls if c["index"] == 203]
        if len(starts) != 1 or starts[0]["result"] != {"type": "boolean", "value": True}:
            raise ValueError(f"{script}: missing successful relative animation")
        start = starts[0]
        unit = start["args"][0]
        if unit in units or unit in ("none", "0xffffffff"):
            raise ValueError(f"{script}: missing distinct aircraft")
        units.add(unit)
        playing = {c["tick"] for c in calls if c["index"] == 207 and c["args"] == [unit]
                   and c["result"] == {"type": "boolean", "value": True}}
        if not any(c["index"] == 199 and c["args"] == [unit] and c["tick"] in playing
                   and c["tick"] - start["tick"] >= delay and (c["result"] or {}).get("value", 0) > 0
                   for c in calls):
            raise ValueError(f"{script}: missing live touchdown frame")


def ark_actors(sample, orders):
    """Compare script operands, live squad totals and distinct AI units."""
    ai = sample["ai"]
    if not (ai["globals"] and ai["globals"]["on"] and ai["globals"]["initialised"]):
        raise ValueError("Bowl 1 AI is inactive")
    squads = {s["name"]: s for s in sample["squads"]}
    expected = []
    units = set()
    for name, starts, count in ARK_ROWS:
        s = squads.get(name)
        if not s or (s["starts"], s["actors"]) != (starts, count):
            raise ValueError(f"{name}: expected {count} actors from {starts} starts, got {s}")
        if count:
            expected.append(s["index"])
        live = [a["unit"] for a in ai["actors"] if a["squad"] == s["index"] and a["unit"]]
        if len(live) != count or len(set(live) - units) != count:
            raise ValueError(f"{name}: missing or repeated live AI unit")
        units.update(live)
    if ([int(c["args"][0], 0) for c in orders] != expected
            or any(c["script"] != "bowl_1" or c["index"] != 290 for c in orders)
            or any(b["tick"] - a["tick"] != 1 for a, b in zip(orders, orders[1:]))):
        raise ValueError("wrong Bowl 1 placement sequence or spacing")


def ark_bowl(call, case, captures):
    """Read a fresh Ark opening, moving only player zero between safe floors."""
    prefix = case.split(":")[0] + "-ark-"
    destination = captures / (prefix + "bowl.json")
    at = call("session.status")["at"]
    if at["mode"] != "campaign" or at["phase"] != "gameplay":
        raise ValueError("expected live Ark campaign")
    scenario = check_scenario(call, "halo3/070_waste", at["map"])
    events = []
    samples = []
    evidence = dict(case=case, scenario=scenario, method="controlled player placements",
                    events=events, samples=samples, complete=False)
    cursor = 0

    def save():
        destination.write_text(json.dumps(evidence, indent=2) + "\n")

    def sample(label, controls):
        nonlocal cursor
        player = call("sim.view", roots=["player"])["player"].get("0")
        state = {g["name"]: g["value"] for g in call("hs.globals")["globals"]}
        page = call("hs.calls", since=cursor, limit=4096)
        if [c["seq"] for c in page["calls"]] != list(range(cursor, page["next"])) or page["next"] < cursor:
            raise ValueError(f"{label}: lost Ark call history")
        cursor = page["next"]
        # Keep every successful volume hit, including an unexpected rear bypass.
        events.extend(c for c in page["calls"] if c["index"] in (199, 203, 290, 291, 588, 751)
                      or c["index"] in (33, 207) and (c["result"] or {}).get("value") is True)
        row = dict(label=label, player=player, state=state, faults=call("hs.faults")["faults"],
                   checkpoint=call("campaign.checkpoint"), saves=[c for c in events if c["index"] == 588])
        samples.append(row)
        save()
        if (not player or player["health"] <= 0 or row["faults"] or row["checkpoint"]["revert_requested"]
                or samples[0]["player"]["unit"] != player["unit"]
                or len(samples) > 1 and samples[-2]["checkpoint"]["tick"] > row["checkpoint"]["tick"]):
            raise ValueError(f"{label}: lost player, script fault or revert")
        values = tuple(state.get(k, {}).get("number") for k in
                       ("g_insertion_index", "s_lz_progression", "s_b1_progression"))
        if values != (1, *controls):
            raise ValueError(f"{label}: unexpected Ark controls {values}")
        return row

    def wait(ticks):
        call("session.wait", until={"ticks": ticks}, timeout_ms=400000)

    def checkpoint(start, row, script, controls):
        if not checkpoint_written(start, row):
            wait(215)
            row = sample(script + "-settled", controls)
        if (not checkpoint_written(start, row) or len(row["saves"]) != len(start["saves"]) + 1
                or row["saves"][-1]["script"] != script):
            raise ValueError(f"{script}: missing fresh completed checkpoint")
        return row

    def frame(label):
        shutil.copyfile(call("render.capture")["path"], captures / (prefix + label + ".png"))

    def floor(pos, expected):
        start = [pos[0], pos[1], pos[2] + 0.5]
        hit = call("collision.trace", start=start, delta=[0, 0, -1], flags=1)
        if (not hit["hit_type"] or not 0 <= hit["fraction"] <= 1
                or not math.isclose(start[2] - hit["fraction"], expected, abs_tol=0.025)):
            raise ValueError(f"{pos}: unexpected active collision floor")
        return start[2] - hit["fraction"]

    try:
        start = sample("insertion", (0, 0))
        flags = [f"b_lz_pelican_{i}_arrived" for i in range(2)]
        if start["saves"] or any(start["state"].get(k, {}).get("boolean") is not False for k in flags):
            raise ValueError("expected fresh Ark flights before the chapter save")
        # Drain before the per-tick cave poll can evict the intro bindings.
        wait(350)
        sample("approach", (0, 0))
        wait(500)
        chapter = checkpoint(start, sample("arrival", (0, 0)), "070_chapter_installation", (0, 0))
        ark_flights(events)
        if any(chapter["state"][k].get("boolean") is not True for k in flags):
            raise ValueError("both arrival flags required")
        shown = [c for c in events if c["index"] == 751]
        if (len(shown) != 1 or shown[0]["script"] != "070_chapter_installation"
                or shown[0]["args"] != ["0"] or shown[0]["seq"] <= chapter["saves"][0]["seq"]):
            raise ValueError("missing Ark objective zero after chapter save")
        frame("chapter")
        for volume, lz, bowl, pos, height in ARK_GATES:
            before = floor(pos, height)
            since = cursor
            call("sim.state.set", player="player.0", pos=list(pos), exact=True)
            wait(45 if volume in (139, 274) else 20)
            row = sample(str(volume), (lz, bowl))
            row.update(target=pos, before=before, after=floor(pos, height))
            player = row["player"]
            if (player["physics"]["airborne"] or abs(row["after"] - before) > 0.01
                    or not math.dist(player["pos"], [*pos[:2], row["after"]]) <= 0.35):
                raise ValueError(f"{volume}: player did not land on verified floor")
            script = "lz_player_progression" if volume in (136, 137, 274, 275) else "b1_player_progression"
            hits = [c for c in events if c["seq"] >= since and c["index"] == 33 and c["script"] == script]
            if [int(c["args"][0], 0) for c in hits] != [volume]:
                raise ValueError(f"{volume}: missing or unexpected positive volume test")
            orders = [c for c in events if c["index"] in (290, 291)]
            if lz < 30:
                row["squads"] = call("sim.ai.squads")["squads"]
                if any(s["actors"] for s in row["squads"] if s["name"].startswith("cov_b1_")):
                    raise ValueError("live Bowl 1 actors before LZ control 30")
                if orders or row["saves"] != chapter["saves"]:
                    raise ValueError("Bowl 1 started before LZ control 30")
            elif volume == 274:
                row.update(ai=call("world.ai"), squads=call("sim.ai.squads")["squads"])
                ark_actors(row, orders)
                frame("defenders")
                written = checkpoint(chapter, row, "bowl_1", (lz, bowl))
                if not hits[0]["seq"] < written["saves"][-1]["seq"] < orders[0]["seq"]:
                    raise ValueError("incorrect Bowl 1 trigger, save and placement order")
            elif len(orders) != 7 or len(row["saves"]) != 2:
                raise ValueError("unexpected extra Bowl 1 save or placement")
        frame("rear")
        evidence["complete"] = True
    finally:
        save()
    print(f"{case}  Ark flights, two checkpoints, 17 Normal defenders and Bowl 1 rear", flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--h2", default="h2")
    parser.add_argument("--captures", type=Path, help="save spawn frames and camera data here")
    parser.add_argument("--gate", action="store_true", help="operate Last Resort's gate and check both machines")
    parser.add_argument("--ledges", action="store_true", help="compare walking and jumping onto two Last Resort ledges")
    parser.add_argument("--jump", action="store_true", help="measure standing jump height and landing at spawn")
    parser.add_argument("--first-person", action="store_true", help="check Halo 1 or Halo 3 spawn draws and transform scales")
    parser.add_argument("--campaign", action="store_true", help="check campaign mode instead of Slayer")
    sierra = parser.add_mutually_exclusive_group()
    sierra.add_argument("--sierra-dam", choices=("main", "alternate"),
                        help="probe automatic changes from the crater to the dam over retained ground")
    parser.add_argument("--path-b", action="store_true",
                        help="include the Path B Jackal pools and objectives after Substation")
    parser.add_argument("--substation", action="store_true",
                        help="exercise Grunt Camp, Path A and Substation on the chosen --sierra-dam route")
    parser.add_argument("--grunt-camp", action="store_true",
                        help="exercise the camp actors and controls on the chosen --sierra-dam route")
    sierra.add_argument("--sierra-route", action="store_true",
                        help="probe Sierra's scripted gates via controlled teleports, saving the observations")
    parser.add_argument("--sierra-revert", action="store_true",
                        help="restore the first checkpoint on --sierra-route and replay the second objective")
    parser.add_argument("--workertown-route", action="store_true",
                        help="check Floodgate opening triggers and saves via controlled placements")
    parser.add_argument("--crows-nest-route", action="store_true",
                        help="check Crow’s Nest through Hangar A position 3 with controlled placements and two walks")
    parser.add_argument("--tsavo-route", action="store_true",
                        help="check Tsavo Highway controls, cavern saves and automatic changes through de")
    parser.add_argument("--covenant-route", action="store_true",
                        help="check the beach and first tower changes on The Covenant")
    parser.add_argument("--ark-bowl", action="store_true",
                        help="verify Normal Ark flights and Bowl 1 directly or after --floodgate-exit")
    parser.add_argument("--floodgate-exit", action="store_true",
                        help="continue the Warehouse route, press the Cortana control and check The Ark loads")
    parser.add_argument("--warehouse-route", action="store_true",
                        help="continue Workertown through the Floodship checkpoint via automatic BSP changes")
    parser.add_argument("--launchers", action="store_true", help="test both Guardian cannons and the main lift with no input")
    parser.add_argument("socket")
    parser.add_argument("cases", nargs="*")
    args = parser.parse_args()
    if args.first_person and (not args.captures or not args.cases or
                             any(not c.startswith(("halo1:", "halo3:")) for c in args.cases)):
        parser.error("--first-person requires --captures and explicit Halo 1 or Halo 3 sandbox cases")
    if args.path_b:
        args.substation = True
    if args.substation and not args.sierra_dam:
        parser.error("--substation needs --sierra-dam main or alternate")
    if args.grunt_camp and not args.sierra_dam:
        parser.error("--grunt-camp needs --sierra-dam main or alternate")
    if args.sierra_revert and not args.sierra_route:
        parser.error("--sierra-revert needs --sierra-route")
    if args.sierra_route or args.sierra_dam:
        if not args.captures or not args.cases or any(
                c.partition(":")[2] not in ("halo3/010_jungle", "halo3_010_jungle") for c in args.cases):
            parser.error("a Sierra probe needs --captures and explicit sandbox:halo3/010_jungle cases")
        args.campaign = True
    if args.crows_nest_route:
        if not args.captures or not args.cases or any(
                c.partition(":")[2] not in ("halo3/020_base", "halo3_020_base") for c in args.cases):
            parser.error("--crows-nest-route needs --captures and explicit sandbox:halo3/020_base cases")
        args.campaign = True
    if args.tsavo_route:
        if not args.captures or not args.cases or any(
                c.partition(":")[2] not in ("halo3/030_outskirts", "halo3_030_outskirts") for c in args.cases):
            parser.error("--tsavo-route needs --captures and explicit sandbox:halo3/030_outskirts cases")
        args.campaign = True
    if args.covenant_route:
        if not args.captures or not args.cases or any(
                c.partition(":")[2] not in ("halo3/100_citadel", "halo3_100_citadel") for c in args.cases):
            parser.error("--covenant-route needs --captures and explicit sandbox:halo3/100_citadel cases")
        args.campaign = True
    if args.ark_bowl:
        stem = "050_floodvoi" if args.floodgate_exit else "070_waste"
        if not args.captures or not args.cases or any(
                c.partition(":")[2] not in (f"halo3/{stem}", f"halo3_{stem}") for c in args.cases):
            parser.error(f"--ark-bowl needs --captures and explicit sandbox:halo3/{stem} cases")
        args.campaign = True
    if args.floodgate_exit:
        args.warehouse_route = True
    if args.warehouse_route:
        args.workertown_route = True
    if args.workertown_route:
        if not args.captures or not args.cases or any(
                c.partition(":")[2] not in ("halo3/050_floodvoi", "halo3_050_floodvoi") for c in args.cases):
            parser.error("--workertown-route needs --captures and explicit sandbox:halo3/050_floodvoi cases")
        args.campaign = True
    if args.ledges:
        if args.campaign or args.launchers or any(c not in ("halo3:halo3/zanzibar", "halo3:halo3_zanzibar") for c in args.cases):
            parser.error("--ledges needs the Halo 3 sandbox on Last Resort")
        if not args.cases:
            args.cases = ["halo3:halo3/zanzibar"]
    if args.gate:
        cases = [f"{s}:halo3/zanzibar" for s in ("halo3", "halo2", "halo1")]
        if args.campaign or args.launchers or any(c.replace("halo3_", "halo3/") not in cases for c in args.cases):
            parser.error("--gate requires Halo 3 Last Resort in multiplayer")
        if not args.cases:
            args.cases = cases
    if args.campaign and not args.cases:
        parser.error("--campaign requires an explicit sandbox:level")
    if args.launchers:
        if args.campaign or any(case.partition(":")[2] not in ("halo3_guardian", "halo3/guardian") for case in args.cases):
            parser.error("--launchers requires Halo 3 Guardian in multiplayer")
        if not args.cases:
            args.cases = [f"{sandbox}:halo3_guardian" for sandbox in ("halo3", "halo2", "halo1")]

    def call(method, *, rpc_timeout=None, **params):
        # A cold debug run can spend most of the normal deadline loading
        # the joined BSP. Keep the same tick targets at slower frame rates.
        if args.campaign and method == "session.wait":
            params["timeout_ms"] = max(400_000, params.get("timeout_ms", 0))
        timeout = rpc_timeout or max(230, math.ceil(params.get("timeout_ms", 0) / 1000) + 10)
        cmd = [args.h2, "agent", "--socket", args.socket, "--timeout", str(timeout),
               method, json.dumps(params)]
        result = subprocess.run(cmd, text=True, capture_output=True, timeout=timeout + 5)
        if result.returncode:
            raise RuntimeError(f"{method}: {(result.stderr or result.stdout).strip()}")
        return json.loads(result.stdout)

    call("session.methods")
    failed = 0
    for case in args.cases or CASES:
        try:
            z, distance = run(call, case, args.captures, args.campaign, args.jump, args.first_person,
                              crows_nest=args.crows_nest_route)
            if args.tsavo_route:
                tsavo_route(call, case, args.captures)
            if args.covenant_route:
                covenant_route(call, case, args.captures)
            if args.sierra_dam:
                sierra_dam(call, case, args.captures, args.sierra_dam == "alternate", camp=args.grunt_camp, station=args.substation, path_b=args.path_b)
            if args.sierra_route:
                sierra_route(call, case, args.captures, revert=args.sierra_revert)
            if args.crows_nest_route:
                crows_nest_route(call, case, args.captures)
            if args.warehouse_route:
                opening_doors = call("hs.calls", builtin="device_set_position_immediate")["calls"]
            if args.workertown_route:
                workertown_route(call, case, args.captures)
            if args.warehouse_route:
                warehouse_route(call, case, args.captures, opening_doors)
            if args.floodgate_exit:
                floodgate_exit(call, case, args.captures)
            if args.ark_bowl:
                ark_bowl(call, case, args.captures)
            if args.ledges:
                last_resort_ledges(call, args.captures)
            if args.gate:
                last_resort_gate(call, case, args.captures)
            if args.launchers:
                guardian_launchers(call, case, args.captures)
            print(f"{case}\tPASS\tz={z:.3f}\twalk={distance:.3f}", flush=True)
        except (RuntimeError, ValueError, KeyError, subprocess.TimeoutExpired) as error:
            failed += 1
            print(f"{case}\tFAIL\t{' '.join(str(error).split())}", flush=True)
    return int(failed != 0)


if __name__ == "__main__":
    sys.exit(main())
