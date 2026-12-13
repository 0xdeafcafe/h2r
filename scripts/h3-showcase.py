#!/usr/bin/env python3
"""Halo 3 sandbox showcase driver (docs/games/h3/sandbox-audit.md). Run it through
scripts/h3-showcase.sh (which runs it with `python3 -I`). It drives a running
`h2 serve` through `h2 agent`: weapons, grenades and movement on guardian,
vehicles on riverworld. Per step it takes screenshots (`render.capture`,
default frame names under ~/Library/Caches/h2recomp/frames), keeps the probe
report as JSON, and judges pass or fail. It writes summary-<phase>.md and
steps-<phase>.json to the output directory.

Usage: h3-showcase.py guardian|riverworld SOCKET OUTDIR"""
import json
import os
import runpy
import subprocess
import sys
import threading

H2 = os.environ.get("H2_BIN", "h2")
W3 = "halo3\\objects\\"
SOCK = None
OUT = None
RESULTS = []
# Both drivers run under python -I, without the scripts directory on sys.path.
h3_jump_landed = runpy.run_path(os.path.join(os.path.dirname(__file__), "h3-mp-check.py"))["h3_jump_landed"]


def call(method, params=None, timeout=60):
    cmd = [H2, "agent", "--socket", SOCK, "--timeout", str(timeout), method]
    if params is not None:
        cmd.append(json.dumps(params))
    p = subprocess.run(cmd, capture_output=True, text=True)
    if p.returncode != 0:
        raise RuntimeError(f"{method}: {(p.stderr or p.stdout).strip()[:300]}")
    try:
        return json.loads(p.stdout)
    except ValueError:
        return {"raw": p.stdout}


def ticks(n):
    call("session.wait", {"until": {"ticks": n}, "timeout_ms": 60000}, 70)


def shot():
    try:
        return call("render.capture", {}).get("path")
    except Exception as e:  # a missing frame is reported, never fatal
        return f"capture failed: {e}"


def hexid(v):
    s = v if isinstance(v, str) else (v.get("id") or v.get("object") or "")
    return str(s).split(".")[-1].removeprefix("0x").lower()


def player():
    return call("world.query", {"kind": ["player"], "limit": 1})["objects"][0]


def teleport(pos, yaw=None):
    p = {"player": 0, "pos": pos}
    if yaw is not None:
        p["yaw"] = yaw
    call("sim.state.set", p)
    ticks(5)


def record(name, checks, shots, detail=None, error=None):
    ok = error is None and all(checks.values())
    RESULTS.append({"step": name, "pass": ok, "checks": checks, "frames": shots,
                    "error": error, "detail": detail})
    print(("PASS " if ok else "FAIL ") + name, checks, error or "", flush=True)


def run_probe(method, params, shot_at):
    """Run a probe in a thread and take a screenshot `shot_at` ticks in."""
    box = {}

    def go():
        try:
            box["r"] = call(method, params, 120)
        except Exception as e:
            box["e"] = str(e)

    t = threading.Thread(target=go)
    t.start()
    shots = []
    try:
        ticks(shot_at)
        shots.append(shot())
    except Exception as e:
        shots.append(f"capture failed: {e}")
    t.join()
    return box.get("r"), box.get("e"), shots


def save(name, report):
    with open(os.path.join(OUT, name + ".json"), "w") as f:
        json.dump(report, f, indent=1)


def rows_of(r):
    return [r["initial"]] + r["ticks"]


def weapon_checks(r, kind):
    rows = rows_of(r)
    init = rows[0]
    shots = [s for row in r["ticks"] for s in row.get("shots", [])]
    projectiles = sum(len(s.get("projectiles", [])) for s in shots)
    cmds = " ".join(c["what"].lower() for row in r["ticks"] for c in row.get("commands", []))
    w3 = [x.get("store", {}).get("weapon", {}).get("h3_weapon", {}) for x in rows]
    if kind == "melee":
        return {"melee_command": "melee" in cmds or "strike" in cmds}
    c = {
        "ammo_dropped": min(x["loaded"] for x in rows) < init["loaded"]
        or max(x["heat"] for x in rows) > init["heat"] + 0.01,
        "projectile_spawned": projectiles > 0,
    }
    if kind == "charge":
        c["charged"] = any(str(x.get("t0_state", "")).startswith("charg") for x in w3)
    if kind == "lock":
        c["locked"] = any(x.get("lock", -1) not in (-1, None) or x.get("locked") for x in w3)
    return c


def hold(t):
    return [{"buttons": ["rt"], "ticks": t}]


# (name, tag under halo3\objects\, kind, capture ticks, pad steps, screenshot tick)
WEAPONS = [
    ("assault_rifle", "weapons\\rifle\\assault_rifle\\assault_rifle", "fire", 70, hold(45), 20),
    ("battle_rifle", "weapons\\rifle\\battle_rifle\\battle_rifle", "fire", 70,
     [{"buttons": ["rt"], "ticks": 3}, {"ticks": 10}] * 3, 6),
    ("spartan_laser", "weapons\\support_high\\spartan_laser\\spartan_laser", "charge", 170,
     hold(110) + [{"ticks": 40}], 70),
    ("shotgun", "weapons\\rifle\\shotgun\\shotgun", "fire", 70,
     [{"buttons": ["rt"], "ticks": 2}, {"ticks": 30}] * 2, 4),
    ("mauler", "weapons\\pistol\\excavator\\excavator", "fire", 70,
     [{"buttons": ["rt"], "ticks": 2}, {"ticks": 12}] * 3, 4),
    ("spiker", "weapons\\rifle\\spike_rifle\\spike_rifle", "fire", 70, hold(40), 20),
    ("brute_shot", "weapons\\support_low\\brute_shot\\brute_shot", "fire", 90,
     [{"buttons": ["rt"], "ticks": 2}, {"ticks": 30}] * 2, 4),
    ("gravity_hammer", "weapons\\melee\\gravity_hammer\\gravity_hammer", "melee", 80,
     [{"buttons": ["b"], "ticks": 2}, {"ticks": 38}] * 2, 6),
    ("needler", "weapons\\pistol\\needler\\needler", "fire", 70, hold(40), 20),
]
# Rocket lock-on: a warthog 25 units ahead, zoom held to acquire, then fire.
LOCK = ("rocket_lock_on", "weapons\\support_high\\rocket_launcher\\rocket_launcher", "lock", 140,
        [{"buttons": ["rs"], "ticks": 60}, {"buttons": ["rs", "rt"], "ticks": 3}, {"ticks": 70}], 62)
AR = "weapons\\rifle\\assault_rifle\\assault_rifle"


def give(path):
    r = call("sim.give", {"player": "player.0", "weapon": W3 + path})
    ticks(5)
    return hexid(r.get("object", r))


def ahead(dist, up=0.0):
    me = player()
    fwd = me.get("forward", [1, 0, 0])
    pos = [me["pos"][i] + fwd[i] * dist for i in range(3)]
    pos[2] += up
    return pos


def weapon_step(name, path, kind, n, steps, shot_at, target=False):
    spawned = None
    try:
        obj = give(path)
        if target:
            spawned = hexid(call("sim.spawn", {"tag": "vehi:" + W3 + "vehicles\\warthog\\warthog",
                                               "pos": ahead(25, 1.0)}))
            ticks(30)
        r, e, shots = run_probe("probe.weapon", {"player": 0, "object": obj, "ticks": n, "steps": steps}, shot_at)
        if e:
            return record(name, {}, shots, error=e)
        save("weapon-" + name, r)
        record(name, weapon_checks(r, kind), shots, detail={"gaps": r.get("gaps")})
    except Exception as e:
        record(name, {}, [], error=str(e))
    finally:
        if spawned:
            try:
                call("world.object.delete", {"id": "vehicle." + spawned})
            except Exception:
                pass


# (name, grenade slot, eqip tag to pick up, or None for the sim.state.set supply)
GRENADES = [("frag", 0, None), ("plasma", 1, None),
            ("spike", 2, "weapons\\grenade\\claymore_grenade\\claymore_grenade"),
            ("firebomb", 3, "weapons\\grenade\\firebomb_grenade\\firebomb_grenade")]


def grenade_step(name, slot, eqip):
    step = "grenade_" + name
    try:
        if eqip is None:
            call("sim.state.set", {"player": 0, "grenades": {"frag": 4, "plasma": 4}})
        else:  # spike and firebomb come by pickup: drop one ahead and walk onto it
            call("sim.spawn", {"tag": "eqip:" + W3 + eqip, "pos": ahead(1.5)})
            ticks(5)
            call("probe.move", {"player": 0, "ticks": 30, "steps": [{"left": [0, 1], "ticks": 25}]}, 60)
        obj = give(AR)
        steps = [{"buttons": ["white"], "ticks": 2}, {"ticks": 6}] * slot + \
                [{"buttons": ["lt"], "ticks": 2}, {"ticks": 45}]
        n = sum(s["ticks"] for s in steps)
        r, e, shots = run_probe("probe.weapon", {"player": 0, "object": obj, "ticks": n, "steps": steps}, n - 30)
        if e:
            return record(step, {}, shots, error=e)
        save("grenade-" + name, r)
        counts = [x.get("grenades", {}).get("counts", [0] * 4) for x in rows_of(r)]
        cmds = " ".join(c["what"].lower() for row in r["ticks"] for c in row.get("commands", [])
                        if c["source"] == "grenade")
        record(step, {
            "had_grenade": len(counts[0]) > slot and max(c[slot] for c in counts) > 0,
            "count_dropped": len(counts[0]) > slot and min(c[slot] for c in counts) < max(c[slot] for c in counts),
            "throw_released": "release" in cmds,
        }, shots, detail={"counts_start": counts[0], "counts_end": counts[-1]})
    except Exception as e:
        record(step, {}, [], error=str(e))


def move_step():
    try:
        steps = [{"left": [0, 1], "ticks": 50}, {"buttons": ["a"], "ticks": 2}, {"ticks": 45},
                 {"buttons": ["ls"], "ticks": 40}]
        n = sum(s["ticks"] for s in steps) + 5
        r, e, shots = run_probe("probe.move", {"player": 0, "ticks": n, "steps": steps}, 25)
        if e:
            return record("walk_jump_crouch", {}, shots, error=e)
        save("move", r)
        rows = rows_of(r)
        p0, p1 = rows[0]["position"], rows[50]["position"]
        walked = sum((a - b) ** 2 for a, b in zip(p0[:2], p1[:2])) ** 0.5
        h3 = [x.get("store", {}).get("h3", {}) for x in rows]
        model = r.get("model")
        jumped = (h3_jump_landed(rows[50:]) if model == "halo3"
                  else model in ("halo1", "halo2") and any(x["airborne"] for x in rows[50:]))
        record("walk_jump_crouch", {
            "walked": walked > 1.0,
            "jumped": jumped,
            "crouched": any(x.get("crouching") for x in h3),
        }, shots, detail={"walked_units": round(walked, 2), "model": r.get("model")})
    except Exception as e:
        record("walk_jump_crouch", {}, [], error=str(e))


# (name, tag under halo3\objects\vehicles\, spawn height; aircraft also hold `a`)
VEHICLES = [("warthog", "warthog\\warthog", 0.5), ("mongoose", "mongoose\\mongoose", 0.5),
            ("ghost", "ghost\\ghost", 0.5), ("banshee", "banshee\\banshee", 2.0),
            ("scorpion", "scorpion\\scorpion", 0.5), ("hornet", "hornet\\hornet", 2.0),
            ("chopper", "brute_chopper\\brute_chopper", 0.5)]


def vehicle_step(name, path, lift, home, yaw):
    step = "vehicle_" + name
    vid = None
    try:
        teleport(home, yaw)
        fwd = player().get("forward", [1, 0, 0])
        pos = [home[0] + fwd[0] * 4, home[1] + fwd[1] * 4, home[2] + lift]
        vid = hexid(call("sim.spawn", {"tag": "vehi:" + W3 + "vehicles\\" + path, "pos": pos, "yaw": yaw}))
        ticks(40)
        s_spawn = shot()
        call("input.pad", {"player": 0, "steps": [{"buttons": ["x"], "ticks": 60}]})
        ticks(62)
        if not player().get("vehicle"):
            near = call("sim.interaction", {"radius": 8})
            save("vehicle-" + name + "-interaction", near)
            return record(step, {"entered": False}, [s_spawn],
                          detail={"interaction_record": near.get("record")})
        before = call("world.object", {"id": "vehicle." + vid})["object"]["pos"]
        flying = lift > 1
        call("input.pad", {"player": 0, "steps": [{"left": [0, 1], "buttons": ["a"] if flying else [],
                                                    "ticks": 150}]})
        ticks(75)
        s_drive = shot()
        ticks(80)
        after = call("world.object", {"id": "vehicle." + vid})["object"]["pos"]
        moved = sum((a - b) ** 2 for a, b in zip(before, after)) ** 0.5
        record(step, {"entered": True, "moved": moved > 2.0}, [s_spawn, s_drive],
               detail={"moved_units": round(moved, 2)})
    except Exception as e:
        record(step, {}, [], error=str(e))
    finally:
        try:
            call("input.release", {"player": 0})
            teleport(home, yaw)
            if vid:
                call("world.object.delete", {"id": "vehicle." + vid})
        except Exception:
            pass


def summary(phase):
    lines = ["# Halo 3 sandbox showcase: " + phase, "",
             "| Step | Result | Checks | Frames |", "|---|---|---|---|"]
    for r in RESULTS:
        cks = ", ".join(f"{k}={'yes' if v else 'NO'}" for k, v in r["checks"].items()) or (r["error"] or "")
        frames = "<br>".join(str(f) for f in r["frames"])
        lines.append(f"| {r['step']} | {'pass' if r['pass'] else 'FAIL'} | {cks} | {frames} |")
    lines += ["", f"{sum(r['pass'] for r in RESULTS)} of {len(RESULTS)} steps passed."]
    return "\n".join(lines) + "\n"


def main():
    global SOCK, OUT
    phase, SOCK, OUT = sys.argv[1], sys.argv[2], sys.argv[3]
    os.makedirs(OUT, exist_ok=True)
    me = player()
    save("player-start-" + phase, me)
    if phase == "guardian":
        for w in WEAPONS:
            weapon_step(*w)
        weapon_step(*LOCK, target=True)
        for g in GRENADES:
            grenade_step(*g)
        move_step()
    else:
        for v in VEHICLES:
            vehicle_step(v[0], v[1], v[2], me["pos"], me.get("yaw", 0.0))
    text = summary(phase)
    with open(os.path.join(OUT, f"summary-{phase}.md"), "w") as f:
        f.write(text)
    with open(os.path.join(OUT, f"steps-{phase}.json"), "w") as f:
        json.dump(RESULTS, f, indent=1)
    print(text)
    sys.exit(0 if all(r["pass"] for r in RESULTS) else 1)


if __name__ == "__main__":
    main()
