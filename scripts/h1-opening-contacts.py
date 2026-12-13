"""Check the CE landing sites through the same game socket as h1-boot-sweep."""

import json
import math
import subprocess
import sys


# World-space intersections of the original collision surfaces. Check the
# roof and side of the a30 hull, then four different a50 rocks. A plain
# terrain hit beneath a prop is a miss even if the trace reports a surface.
RAYS = {
    "a30": [
        ([31.48, -102.57, 64], [0, 0, -7], 59.71209),
        ([31.33, -101.57, 64], [0, 0, -7], 59.53921),
        ([31.63, -103.57, 64], [0, 0, -7], 59.75933),
        ([32.52, -102.57, 59.4], [-1.5, 0, 0], 32.20230),
        ([32.52, -103.57, 59.4], [-1.5, 0, 0], 32.25947),
        ([32.52, -101.57, 59.4], [-1.5, 0, 0], 31.90064),
    ],
    "a50": [
        ([28.299, -26.690, 94], [0, 0, -10], 88.70098),
        ([34.959, -21.18, 94], [0, 0, -10], 89.51396),
        ([33, -28.604, 88.5], [6, 0, 0], 35.85657),
        ([8.335, -29.5, 87.52], [0, 5.5, 0], -27.35145),
    ],
}


def check(stem, ask):
    passed = True
    for start, delta, expected in RAYS[stem]:
        # Terrain and structure instances, excluding water and object proxies.
        hit = ask("collision.trace", {"start": start, "delta": delta, "flags": 5})
        axis = next(i for i, distance in enumerate(delta) if distance)
        point = hit.get("position")
        if (hit["at"]["map"] != stem or hit.get("hit_type") != 3 or not point
                or not math.isclose(point[axis], expected, abs_tol=0.003)):
            print(f"Expected instance at axis {axis} = {expected} from {start}, got {hit}")
            passed = False

    if stem == "a30":
        sample = ask("sim.objects", {"kinds": ["bipd"]})
        # The three automatic placements by the wreck are independent
        # of the extra bodies created later by setup_dead.
        marines = [
            obj for obj in sample["objects"]
            if obj["unit"]["team"] == 2 and obj["unit"]["player"] is None
            and math.dist(obj["position"], [31.48, -102.57, 58.65]) < 5
        ]
        if sample["at"]["map"] != stem or len(marines) < 3 or any(
            not obj["vitality"]["depleted"] for obj in marines
        ):
            print("Expected dead Marines beside the wreck", [
                (obj["id"], obj["position"], obj["vitality"]) for obj in marines
            ])
            passed = False
    return passed


if __name__ == "__main__":
    h2, socket, level = sys.argv[1:]

    def agent(method, params):
        result = subprocess.check_output(
            [h2, "agent", "--socket", socket, "--timeout", "60", method, json.dumps(params)]
        )
        return json.loads(result)

    sys.exit(0 if check(level, agent) else 1)
