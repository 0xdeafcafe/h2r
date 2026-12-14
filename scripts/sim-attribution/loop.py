"""Verify a fetched lab sim A/B and show median wall and loop costs in ms."""

import argparse
import json
import math
from pathlib import Path
from statistics import median


def sample(report, expected_ticks):
    hashes = report["state_hashes_v1"]
    components = report["state_components_v1"]
    if (not components or not hashes or report["nav"] != "loaded" or report["ticks"] != expected_ticks
            or len(hashes) != expected_ticks or components.get("truncated_after") is not None
            or [h["tick"] for h in hashes] != [row["tick"] for row in components["ticks"]]
            or any(not h.get("gameplay") for h in hashes)
            or any(b["tick"] != a["tick"] + 1 for a, b in zip(hashes, hashes[1:]))):
        raise ValueError("incomplete match, missing nav or incomplete verification series")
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


def compare(root, repeats, ticks):
    if repeats < 1 or ticks < 1:
        raise ValueError("repeat and tick counts must be positive")
    results = {}
    reference = None
    for arm in ("base", "fast"):
        samples = []
        for n in range(1, repeats + 1):
            paths = list(root.rglob(f"sim/{arm}-r{n}/report.json"))
            if len(paths) != 1:
                raise ValueError(f"expected one report for {arm}-r{n}, found {len(paths)}")
            path = paths[0]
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
    args = parser.parse_args()
    try:
        base, fast = compare(args.root, args.repeat, args.ticks)
    except (OSError, KeyError, ValueError, TypeError) as error:
        parser.error(str(error))
    print(f"{2 * args.repeat} runs agree on all {args.ticks} hashes and component rows")
    print(f"{'median ms':22} {'base':>9} {'fast':>9} {'saved':>9}")
    for name, value in base.items():
        if value or fast[name]:
            print(f"{name:22} {value:9.5f} {fast[name]:9.5f} {value - fast[name]:9.5f}")
