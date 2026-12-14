#!/usr/bin/env python3
"""Drive a fresh, disposable Ascension Forge session and capture the player guide.

Start h2 play --editor --forge --level halo2/ascension --editor-size 1280x720
with an explicit H2_AGENT socket, then run this script with the same H2_AGENT.
Leaves one unsaved edit in the session. Never opens or overwrites a variant.
"""
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[1]
DEST = Path(sys.argv[1]) if len(sys.argv) > 1 else ROOT / "docs/images/forge"
H2 = os.environ.get("H2", "h2")
SOCKET = os.environ["H2_AGENT"]


def agent(method, params=None):
    command = [H2, "agent", "--socket", SOCKET, "--timeout", "70", method]
    if params is not None:
        command.append(json.dumps(params))
    return json.loads(subprocess.check_output(command))


def expect(ok, detail):
    if not ok:
        raise SystemExit(f"Unexpected Forge state: {detail}")


def settle(ticks=22):
    agent("session.wait", {"until": {"ticks": ticks}, "timeout_ms": 15000})


def action(name):
    expect(agent("forge.input", {"action": name})["queued"], name)
    settle()


def panel(title):
    audit = agent("ui.audit", {})
    view = audit.get("forge_panel")
    expect(view and view["title"] == title and view["focus"] == audit["focused_row"], view)
    return view


def press(key):
    audit = agent("ui.audit", {})
    params = {"target": audit["target"], "action": key}
    if key == "choose":
        params["row"] = audit["focused_row"]
    expect(agent("ui.press", params)["delivered"], params)
    settle(10 if key in ("down", "up") else 24)


def focus(title, label):
    view = panel(title)
    index = next((view["start"] + i for i, r in enumerate(view["rows"])
                  if r["label"] == label and r["enabled"]), None)
    expect(index is not None, view)
    delta = index - view["focus"]
    for _ in range(abs(delta)):
        press("down" if delta > 0 else "up")
    view = panel(title)
    expect(view["focus"] == index, view)
    return view


def shot(name):
    frame = agent("render.capture", {})
    path = DEST / (name + ".png")
    shutil.copyfile(frame["path"], path)
    print(f"{path.name} at tick {frame['at']['tick']}", flush=True)


def main():
    agent("session.wait", {"until": {"phase": "gameplay", "map_ticks": 90},
                           "timeout_ms": 60000})
    state = agent("forge.status")
    expect(state["monitor"] and not state["ui_up"] and not state["dirty"]
           and not state["budget"]["used"] and state["tool"] == "objects"
           and state["rotation_snap"] == 15, "start a fresh Forge map")
    DEST.mkdir(parents=True, exist_ok=True)
    if state["overlays"]["markers"]:
        action("overlays")
        focus("OVERLAYS", "Markers")
        press("choose")
        focus("MARKERS", "Off")
        press("choose")
        press("back")
        expect(not agent("forge.status")["overlays"]["markers"], "markers still on")

    # Rise past the starting platform and turn toward the outer tower.
    for _ in range(18):
        agent("forge.input", {"movement": [0, 0, 1], "look": [0.85, -0.16]})
    settle()
    action("palette")
    focus("OBJECTS", "Scenery")
    shot("objects")
    press("choose")
    focus("SCENERY", "Boulder (granite, small)")
    shot("scenery")
    press("choose")
    expect(agent("forge.status")["placing"] is not None, "no placement preview")
    for _ in range(8):
        agent("forge.input", {"look": [0, -0.93]})
    for _ in range(8):
        agent("forge.input", {"rotating": True, "movement": [0, 1, 0]})
    for _ in range(10):
        agent("forge.input", {"movement": [0, 0, -1]})
    settle()
    action("accept")
    state = agent("forge.status")
    expect(state["budget"]["used"] == 1 and state["dirty"], "placement failed")
    shot("placed")
    for command, count in [("undo", 0), ("redo", 1)]:
        action(command)
        expect(agent("forge.status")["budget"]["used"] == count, command)

    action("settings")
    focus("TOOL SETTINGS", "Rotation snap")
    press("choose")
    view = focus("ROTATION SNAP", "45 degrees")
    expect(view["rows"][view["current"] - view["start"]]["label"] == "15 degrees", view)
    shot("rotation")
    press("choose")
    panel("TOOL SETTINGS")
    press("back")
    expect(agent("forge.status")["rotation_snap"] == 45, "rotation snap")

    action("properties")
    title = agent("ui.audit", {})["forge_panel"]["title"]
    expect("BOULDER" in title, title)
    focus(title, "Edit")
    shot("actions")
    press("choose")
    focus(title, "Z")
    shot("coordinates")
    press("back")
    if agent("forge.status")["ui_up"]:
        panel(title)
        press("back")

    action("toggle")
    settle(90)
    expect(not agent("forge.status")["monitor"], "player mode")
    action("toggle")
    state = agent("forge.status")
    expect(state["monitor"] and state["budget"]["used"] == 1, "return to editing")
    action("menu")
    view = panel("FORGE")
    if view["tab"] == "Options":
        press("right")
    view = focus("FORGE", "Save")
    expect(view["tab"] == "Map variants", view)
    shot("variants")
    press("back")
    state = agent("forge.status")
    expect(not state["ui_up"] and state["dirty"], "return to unsaved map")


if __name__ == "__main__":
    main()
