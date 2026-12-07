#!/usr/bin/env python3
"""Slice 8's live check (docs/games/h1/physics.md, "Slices"): a Halo 1
turret running Halo 1's vehicle step on a converted level, with a Halo 2
crate resting on it, for 600 ticks of a headless `h2 serve`.

    H2_DISC=halo2.iso H2_IMAGE=<image dir> H2_DATA=<data root> \\
        python3 scripts/h1-turret-crate-check.py [--level a50] [--ticks 600]

Needs h2, a built image and `h2 import halo1` (the level in the store).
The serve runs with `game.sandbox=native`, so the level's own movement
model (`halo1`) is the match's.

Steps, all through the agent API:

1. `session.wait` for gameplay; `edit.tags` finds the turret `vehi` (name
   containing `--turret`) and a Halo 2 `bloc` (the first one whose name is
   not under `halo1\\`, or `--crate`).
2. `sim.spawn` the turret `--drop` units above `--pos` (default: player
   0's position plus 4 units along its forward) and let it settle for
   `--settle` ticks; then the crate 1.5 units above the turret.
3. Every `--every` ticks for `--ticks` ticks, `world.object` of both.

Verdict (exit 0 on pass, 1 on fail), each line printed:

- both objects stay in the world, every position finite;
- the turret's last half of the run moves less than `--still` per axis,
  and it stays within `--drift` of where it settled;
- the crate's last half moves less than `--still` per axis, it ends above
  the turret's origin and within `--drift` of it horizontally (it rests on
  the turret, not beside it);
- the serve log names Halo 1's step as running (the tail's
  animation gap, logged once by `StepHost::note_gap`) and never the
  structure gap (`NO_STRUCTURE`: "lends no structure") nor a panic.

A material the Halo 1 type table cannot name logs "a structure material
with no Halo 1 type" once: printed as a warning, not a failure.

Writes the serve log and a JSON of every sample to a temporary
directory it prints. Lanes do not run it.
"""

import argparse
import json
import math
import os
import shutil
import signal
import subprocess
import sys
import tempfile
import time

RAN = "vehicle animation update (0x41b40) is not ported"
NO_STRUCTURE = "lends no structure"
UNTYPED = "a structure material with no Halo 1 type"


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("--level", default=os.environ.get("H2_LEVEL", "a50"))
    ap.add_argument("--turret", default="c gun turret")
    ap.add_argument("--crate", default=None, help="the bloc tag's name (default: the first Halo 2 bloc)")
    ap.add_argument("--pos", default=None, help="x,y,z of the turret's spawn (default: ahead of player 0)")
    ap.add_argument("--drop", type=float, default=0.5)
    ap.add_argument("--settle", type=int, default=90)
    ap.add_argument("--ticks", type=int, default=600)
    ap.add_argument("--every", type=int, default=30)
    ap.add_argument("--still", type=float, default=0.02)
    ap.add_argument("--drift", type=float, default=0.5)
    args = ap.parse_args()

    for var in ("H2_DISC", "H2_IMAGE", "H2_DATA"):
        if not os.environ.get(var):
            sys.exit(f"{var} is not set (see the script's header)")
    h2 = os.environ.get("H2_BIN", "h2")
    work = tempfile.mkdtemp(prefix="h1-turret-crate.")
    print(f"logs: {work}")
    os.makedirs(os.path.join(work, "settings"))
    socket = os.path.join(work, "game.sock")
    log_path = os.path.join(work, "serve.log")
    env = dict(os.environ, H2_LEVEL=args.level, H2_TIER=os.environ.get("H2_TIER", "clang"))
    env.pop("H2_SIM", None)
    env.pop("H2_BOTS", None)
    serve_cmd = [
        h2, "serve", env["H2_DISC"], "--out", env["H2_IMAGE"], "--data", env["H2_DATA"],
        "--settings", os.path.join(work, "settings"), "--no-halo1", "--no-mappack",
        "--set", "game.sandbox=native", "--socket", socket,
    ]
    with open(log_path, "w") as log:
        serve = subprocess.Popen(serve_cmd, stdout=log, stderr=subprocess.STDOUT, env=env)
    try:
        ok = run(h2, socket, serve, log_path, work, args)
    finally:
        if serve.poll() is None:
            serve.send_signal(signal.SIGTERM)
            try:
                serve.wait(timeout=20)
            except subprocess.TimeoutExpired:
                serve.kill()
    print("PASS" if ok else "FAIL")
    if ok:
        shutil.rmtree(os.path.join(work, "settings"), ignore_errors=True)
    return 0 if ok else 1


def agent(h2: str, socket: str, method: str, params: dict | None = None, timeout: float = 600):
    cmd = [h2, "agent", method, json.dumps(params or {}), "--socket", socket]
    r = subprocess.run(cmd, capture_output=True, text=True, timeout=timeout)
    if r.returncode != 0:
        raise RuntimeError(f"{method}: {r.stderr.strip() or r.stdout.strip()}")
    return json.loads(r.stdout)


def run(h2, socket, serve, log_path, work, args) -> bool:
    deadline = time.time() + 300
    while not os.path.exists(socket):
        if serve.poll() is not None or time.time() > deadline:
            print(f"the serve did not open its socket (log: {log_path})")
            return False
        time.sleep(0.2)
    a = lambda m, p=None, t=600: agent(h2, socket, m, p, t)  # noqa: E731
    a("session.wait", {"until": {"phase": "gameplay", "map_ticks": 30}, "timeout_ms": 300000}, 330)

    turret_tag = find_tag(a, "vehi", lambda n: args.turret in n)
    crate_tag = find_tag(a, "bloc", (lambda n: n == args.crate) if args.crate else (lambda n: not n.startswith("halo1\\")))
    if not turret_tag or not crate_tag:
        print(f"no tag: turret {turret_tag!r}, crate {crate_tag!r} (edit.tags on {args.level})")
        return False
    print(f"turret: {turret_tag}\ncrate: {crate_tag}")

    if args.pos:
        base = [float(v) for v in args.pos.split(",")]
    else:
        p = a("world.object", {"id": "player.0"})["object"]
        pos, fwd = p.get("pos"), p.get("forward") or [1.0, 0.0, 0.0]
        if not pos:
            print("player 0 has no position: pass --pos")
            return False
        base = [pos[i] + 4.0 * fwd[i] for i in range(3)]
    spawn = a("sim.spawn", {"tag": f"vehi:{turret_tag}", "pos": [base[0], base[1], base[2] + args.drop]})
    turret = "0x" + spawn["object"].removeprefix("0x")
    start = now(a, turret)
    a("session.wait", {"until": {"map_ticks": start + args.settle}, "timeout_ms": 120000}, 150)
    settled = a("world.object", {"id": turret})["object"]["pos"]
    spawn = a("sim.spawn", {"tag": f"bloc:{crate_tag}", "pos": [settled[0], settled[1], settled[2] + 1.5]})
    crate = "0x" + spawn["object"].removeprefix("0x")

    samples = []
    first = now(a, turret)
    for t in range(0, args.ticks + 1, args.every):
        if t:
            a("session.wait", {"until": {"map_ticks": first + t}, "timeout_ms": 120000}, 150)
        row = {"tick": t}
        for name, oid in (("turret", turret), ("crate", crate)):
            try:
                o = a("world.object", {"id": oid})["object"]
                row[name] = {"pos": o.get("pos"), "velocity": o.get("velocity")}
            except RuntimeError as e:
                row[name] = {"error": str(e)}
        samples.append(row)
    with open(os.path.join(work, "samples.json"), "w") as f:
        json.dump({"turret": turret, "crate": crate, "settled": settled, "samples": samples}, f, indent=1)
    return verdict(samples, settled, log_path, args)


def find_tag(a, group, want):
    r = a("edit.tags", {"group": group, "limit": 4096})
    tags = r if isinstance(r, list) else r.get("tags", [])
    for t in tags:
        name = t.get("name") or ""
        if want(name):
            return name
    return None


def now(a, oid) -> int:
    """The map tick, from the stamp of a read of `oid`."""
    return int(a("world.object", {"id": oid})["at"]["map_ticks"])


def verdict(samples, settled, log_path, args) -> bool:
    ok = True

    def check(cond: bool, what: str):
        nonlocal ok
        print(("ok    " if cond else "FAIL  ") + what)
        ok &= cond

    for row in samples:
        for name in ("turret", "crate"):
            pos = row[name].get("pos")
            if not pos or not all(math.isfinite(v) for v in pos):
                check(False, f"{name} at tick {row['tick']}: {row[name]}")
                return False
    half = samples[len(samples) // 2:]

    def spread(name):
        return max(max(r[name]["pos"][k] for r in half) - min(r[name]["pos"][k] for r in half) for k in range(3))

    def flat(p, q):
        return math.hypot(p[0] - q[0], p[1] - q[1])

    last_t, last_c = samples[-1]["turret"]["pos"], samples[-1]["crate"]["pos"]
    check(spread("turret") < args.still, f"the turret rests: {spread('turret'):.4f} over the last half")
    check(flat(last_t, settled) < args.drift and abs(last_t[2] - settled[2]) < args.drift,
          f"the turret stays where it settled: {flat(last_t, settled):.3f} across, {last_t[2] - settled[2]:+.3f} up")
    check(spread("crate") < args.still, f"the crate rests: {spread('crate'):.4f} over the last half")
    check(last_c[2] > last_t[2] and flat(last_c, last_t) < args.drift,
          f"the crate is on the turret: {last_c[2] - last_t[2]:+.3f} up, {flat(last_c, last_t):.3f} across")

    log = open(log_path, errors="replace").read()
    check(RAN in log, "Halo 1's vehicle step ran (its tail's animation gap is logged)")
    check(NO_STRUCTURE not in log, "no structure gap")
    check("panicked at" not in log, "no panic")
    if UNTYPED in log:
        print(f"warn  {UNTYPED}: a material name the h1-contract table lacks, or no map strings")
    return ok


if __name__ == "__main__":
    sys.exit(main())
