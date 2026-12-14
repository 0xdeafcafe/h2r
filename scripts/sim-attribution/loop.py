"""Verify a fetched lab sim A/B and show median wall and loop costs in ms."""

import argparse
import json
import math
import re
from pathlib import Path
from statistics import median


SWITCHES = {"impl.sim.phantom-journal", "impl.sim.null-scene", "impl.sim.bot-edges"}
INTEGRATED = SWITCHES | {
    "impl.sim.bot-overlap", "impl.sim.verify-worker", "impl.sim.tick-havok",
    "impl.sim.tick-walks", "impl.sim.tick-trees", "impl.sim.tick-views", "impl.sim.tick-heap",
}
OBSERVER = "impl.sim.loop-items"
REQUIRED = {
    "time.tick", "rng.seed", "world.bsp", "world.flags", "havok.world",
    "team.00.score", "team.01.score",
    *(f"player.{slot:02}.{field}" for slot in range(4) for field in ("id", "stats")),
}


def verified_run(root, repeats, integrated):
    # Lab writes the literal H2_FEATURES passed to each step in the summary.
    # Bind every report to the same fetch as its arm settings.
    summaries = list(root.rglob("sim-summary.json"))
    if len(summaries) != 1:
        raise ValueError(f"expected one sim-summary.json, found {len(summaries)}")
    summary = json.loads(summaries[0].read_bytes())
    arms = summary["arms"]
    if summary["repeat"] != repeats or sorted(a["name"] for a in arms) != ["base", "fast"]:
        raise ValueError("expected base and fast arms with the requested repeats")
    observers = set()
    for arm in arms:
        name = arm["name"]
        if arm["failed"] != 0 or arm["steps"] != repeats:
            raise ValueError(f"{name}: failed or missing steps")
        if not isinstance(arm.get("features"), str):
            raise ValueError(f"{name}: missing explicit arm settings")
        flags = [flag.strip() for flag in arm["features"].split(",")]
        switches = INTEGRATED if integrated else SWITCHES
        expected = {("-" if name == "base" else "") + switch for switch in switches}
        if integrated:
            # Extra observer transfers can change scheduling in a timing run.
            expected.add("-" + OBSERVER)
        actual = set(flags) if integrated else set(flags) - {OBSERVER}
        if len(flags) != len(set(flags)) or actual != expected:
            raise ValueError(f"{name}: expected explicit switches {sorted(expected)}")
        observers.add(OBSERVER in flags)
    if len(observers) != 1:
        raise ValueError("loop observers must match across arms")
    return summaries[0].parent / "sim"


def check_digests(hashes, rows):
    # Only the first row is a full image. Every later row is a delta, but
    # time.tick always changes and required keys must never disappear ("-").
    previous = None
    for digest, row in zip(hashes, rows):
        tick = digest["tick"]
        if (type(tick) is not int or row["tick"] != tick
                or (previous is not None and tick != previous + 1)):
            raise ValueError(f"missing or misaligned tick at {tick}")
        if not re.fullmatch(r"[0-9a-f]{16}", digest.get("gameplay") or ""):
            raise ValueError(f"missing or malformed gameplay hash at tick {tick}")
        changed = row.get("changed")
        if not isinstance(changed, dict) or not changed:
            raise ValueError(f"missing component values at tick {tick}")
        if previous is None and not REQUIRED.issubset(changed):
            raise ValueError(f"missing initial components: {sorted(REQUIRED - changed.keys())}")
        if changed.get("time.tick") != str(tick):
            raise ValueError(f"incorrect time.tick at tick {tick}")
        for key, value in changed.items():
            if not isinstance(value, str) or not value.strip() or (
                    key in REQUIRED and value.strip() in {"-", "none", "unreadable"}):
                raise ValueError(f"missing {key} value at tick {tick}")
        if "havok.world" in changed and not re.match(r"hash=[0-9a-f]{16}(?: |$)", changed["havok.world"]):
            raise ValueError(f"malformed havok.world digest at tick {tick}")
        if "rng.seed" in changed and not re.fullmatch(r"0x[0-9a-f]{1,8}", changed["rng.seed"]):
            raise ValueError(f"malformed rng.seed at tick {tick}")
        previous = tick


def sample(report, expected_ticks):
    hashes = report["state_hashes_v1"]
    components = report["state_components_v1"]
    if (not components or not hashes or report["nav"] != "loaded" or report["ticks"] != expected_ticks
            or len(hashes) != expected_ticks or components.get("truncated_after") is not None
            or len(components["ticks"]) != expected_ticks):
        raise ValueError("incomplete match, missing nav or incomplete verification series")
    check_digests(hashes, components["ticks"])
    phases = report["tick_phases"]
    wall = report["wall"]
    loop = phases["loop_ms_per_tick"]
    tick = phases["tick_ms_per_tick"]
    costs = {"wall": wall["ms_per_tick"], "loop": loop, "tick": tick, "gap": loop - tick,
             "all phantom": wall["phantom_build_ms_per_tick"], "all bots": wall["bots_ms_per_tick"]}
    outside = phases["outside"]
    rows = {row["name"]: row["ms_per_tick"] for row in outside["rows"]}
    if (outside["gaps"] <= 0 or not math.isclose(sum(rows.values()), outside["ms_per_gap"], abs_tol=1e-9)
            or not math.isclose(sum(rows.values()) + outside["boundary_ms_per_tick"],
                                costs["gap"], abs_tol=1e-9)):
        raise ValueError("outside rows do not reconcile with loop minus tick")
    costs.update({f"  {k}": v for k, v in rows.items()})
    return hashes, components, costs


def compare(root, repeats, ticks, *, integrated=False):
    if repeats < 1 or ticks < 1:
        raise ValueError("repeat and tick counts must be positive")
    sim = verified_run(root, repeats, integrated)
    results = {}
    reference = None
    for arm in ("base", "fast"):
        samples = []
        for n in range(1, repeats + 1):
            path = sim / f"{arm}-r{n}" / "report.json"
            if not path.is_file():
                raise ValueError(f"missing report for {arm}-r{n}")
            hashes, components, costs = sample(json.loads(path.read_bytes()), ticks)
            if reference is None:
                reference = hashes, components
            if hashes != reference[0]:
                first = next(h["tick"] for h, ref in zip(hashes, reference[0]) if h != ref)
                raise ValueError(f"{path}: state_hashes_v1 differs at tick {first}")
            if components != reference[1]:
                raise ValueError(f"{path}: state_components_v1 differs")
            samples.append(costs)
        results[arm] = {k: median(s[k] for s in samples) for k in samples[0]}
    return results["base"], results["fast"]


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    parser.add_argument("--repeat", type=int, default=3)
    parser.add_argument("--ticks", type=int, default=5400)
    parser.add_argument("--integrated", action="store_true",
                        help="require all loop, tick and concurrency changes with loop observers off")
    args = parser.parse_args()
    try:
        base, fast = compare(args.root, args.repeat, args.ticks, integrated=args.integrated)
    except (OSError, KeyError, ValueError, TypeError) as error:
        parser.error(str(error))
    print(f"{2 * args.repeat} runs agree on all {args.ticks} hashes and component rows")
    print(f"{'median ms':22} {'base':>9} {'fast':>9} {'saved':>9}")
    for name, value in base.items():
        if value or fast[name]:
            print(f"{name:22} {value:9.5f} {fast[name]:9.5f} {value - fast[name]:9.5f}")
