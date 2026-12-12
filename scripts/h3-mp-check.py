#!/usr/bin/env python3
"""Check spawns and movement with a dedicated, settings-enabled h2 serve.

python3 -I scripts/h3-mp-check.py SOCKET [halo3:halo3_guardian ...]

Each case loads a fresh Slayer game. Use a disposable settings directory.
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


def run(call, case, captures=None):
    sandbox, level = case.split(":", 1)
    if call("session.status")["at"]["phase"] == "gameplay":
        call("game.menu")
    call("session.wait", until={"phase": "menu"}, timeout_ms=220000)
    call("settings.set", key="game.sandbox", value=sandbox)
    load = call("game.load", scenario=level)
    if not load["queued"] or load["kind"] != "multiplayer":
        raise ValueError(f"load refused: {load}")
    state = call("session.wait", until={"phase": "gameplay", "map_ticks": 150},
                 timeout_ms=220000)
    path = check_scenario(call, level, state["at"]["map"])
    rules = call("rules.state")
    if not rules["running"] or rules.get("script", "").lower() != "slayer":
        raise ValueError(f"expected Slayer, got {rules.get('refused') or rules.get('script')}")
    view = call("sim.view", roots=["player"])
    player = view["player"].get("0") or {}
    if player.get("health", 0) <= 0:
        raise ValueError("no live player at spawn")
    if not player.get("ammo"):
        raise ValueError("no starting weapon at spawn")
    if captures:
        captures.mkdir(parents=True, exist_ok=True)
        name = case.replace(":", "-").replace("/", "_").replace("\\", "_")
        units = call("sim.objects", kinds=["bipd"])["objects"]
        unit = next((u for u in units if int(u["id"], 16) == int(player["unit"], 16)), None)
        camera = call("render.view.current")
        frame = call("render.capture")
        shutil.copyfile(frame["path"], captures / f"{name}.png")
        info = dict(case=case, scenario=path, camera=camera, player=player, unit=unit, frame=frame)
        (captures / f"{name}.json").write_text(json.dumps(info, indent=2) + "\n")
    report = call("probe.move", player=0, ticks=60,
                  steps=[{"ticks": 15}, {"left": [0, 1], "ticks": 40}, {"ticks": 5}])
    return check_walk(report, sandbox)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--h2", default="h2")
    parser.add_argument("--captures", type=Path, help="save spawn frames and camera data here")
    parser.add_argument("socket")
    parser.add_argument("cases", nargs="*", default=CASES)
    args = parser.parse_args()

    def call(method, **params):
        cmd = [args.h2, "agent", "--socket", args.socket, "--timeout", "230",
               method, json.dumps(params)]
        result = subprocess.run(cmd, text=True, capture_output=True, timeout=235)
        if result.returncode:
            raise RuntimeError(f"{method}: {(result.stderr or result.stdout).strip()}")
        return json.loads(result.stdout)

    call("session.methods")
    failed = 0
    for case in args.cases:
        try:
            z, distance = run(call, case, args.captures)
            print(f"{case}\tPASS\tz={z:.3f}\twalk={distance:.3f}", flush=True)
        except (RuntimeError, ValueError, KeyError, subprocess.TimeoutExpired) as error:
            failed += 1
            print(f"{case}\tFAIL\t{' '.join(str(error).split())}", flush=True)
    return int(failed != 0)


if __name__ == "__main__":
    sys.exit(main())
