#!/usr/bin/env python3
"""Writes play/src/water.ts: central Amsterdam's water as polygons in local
metres around Dam Square, the backdrop's ground (play/src/city.ts).

Source: BGT `waterdeel` from PDOK's OGC API Features,
https://api.pdok.nl/lv/bgt/ogc/v1/collections/waterdeel, CC0 1.0 (public
domain). Run it again to refresh the data:

    python3 play/scripts/water.py            # fetches, then writes water.ts
    python3 play/scripts/water.py cache.json # keeps the download in a file

Only the standard library is used. Vertices snap to a 1 m grid, so two
polygons that share a bank still share it after the points are thinned.
"""

import json
import math
import os
import sys
import urllib.request

API = "https://api.pdok.nl/lv/bgt/ogc/v1/collections/waterdeel/items"
# West, south, east, north: the canal ring, the IJ and the Amstel's mouth.
BBOX = (4.8660, 52.3560, 4.9300, 52.3900)
# Dam Square, the origin (play/src/track.ts, ORIGIN). Keep the two in step.
LAT0, LON0 = 52.3731, 4.8926
# Smaller pieces (ditches, ponds, slivers) are not worth their vertices.
MIN_AREA = 120.0
MIN_HOLE = 400.0
# A point this close (m) to the line between its neighbours is dropped.
THIN = 0.75

A = 6378137.0
E2 = 0.00669437999014


def to_local(lon, lat):
    """East and north of Dam Square in metres; the maths of track.ts `toLocal`."""
    phi = math.radians(LAT0)
    s = math.sin(phi)
    w = math.sqrt(1 - E2 * s * s)
    prime = A / w
    meridian = A * (1 - E2) / (w * w * w)
    east = math.radians(lon - LON0) * prime * math.cos(phi)
    north = math.radians(lat - LAT0) * meridian
    return east, north


def fetch(cache):
    if cache and os.path.exists(cache):
        with open(cache) as f:
            return json.load(f)
    url = f"{API}?bbox={','.join(str(v) for v in BBOX)}&limit=1000&f=json"
    out = []
    while url:
        with urllib.request.urlopen(url) as r:
            page = json.load(r)
        out += page["features"]
        url = next((l["href"] for l in page.get("links", []) if l.get("rel") == "next"), None)
        print(f"{len(out)} features", file=sys.stderr)
    if cache:
        with open(cache, "w") as f:
            json.dump(out, f)
    return out


def area(ring):
    return 0.5 * sum(ring[i][0] * ring[i - 1][1] - ring[i - 1][0] * ring[i][1] for i in range(len(ring)))


def thin(ring):
    """Snap to the 1 m grid, then drop repeats and near-collinear points."""
    pts = []
    for x, y in ring:
        p = (round(x), round(y))
        if not pts or pts[-1] != p:
            pts.append(p)
    if len(pts) > 1 and pts[0] == pts[-1]:
        pts.pop()
    changed = True
    while changed and len(pts) > 3:
        changed = False
        keep = []
        n = len(pts)
        for i in range(n):
            a, b, c = (keep[-1] if keep else pts[i - 1]), pts[i], pts[(i + 1) % n]
            dx, dy = c[0] - a[0], c[1] - a[1]
            span = math.hypot(dx, dy)
            off = abs(dx * (b[1] - a[1]) - dy * (b[0] - a[0])) / span if span else 0.0
            # Only a point between its neighbours goes, never a spike's tip.
            between = (b[0] - a[0]) * dx + (b[1] - a[1]) * dy >= 0 and (c[0] - b[0]) * dx + (c[1] - b[1]) * dy >= 0
            if span and off <= THIN and between:
                changed = True
            else:
                keep.append(b)
        pts = keep
    return pts


def inside(ring):
    w, s, e, n = BBOX
    (x0, y0), (x1, y1) = to_local(w, s), to_local(e, n)
    return any(x0 <= x <= x1 and y0 <= y <= y1 for x, y in ring)


def main():
    cache = sys.argv[1] if len(sys.argv) > 1 else None
    polys = []
    for f in fetch(cache):
        p = f["properties"]
        if p.get("eind_registratie") or p.get("status") != "bestaand" or p.get("relatieve_hoogteligging") != 0:
            continue
        g = f["geometry"]
        parts = [g["coordinates"]] if g["type"] == "Polygon" else g["coordinates"] if g["type"] == "MultiPolygon" else []
        for rings in parts:
            local = [[to_local(lon, lat) for lon, lat, *_ in r] for r in rings]
            if abs(area(local[0])) < MIN_AREA or not inside(local[0]):
                continue
            outer = thin(local[0])
            if len(outer) < 3:
                continue
            holes = [thin(h) for h in local[1:] if abs(area(h)) >= MIN_HOLE]
            polys.append([outer] + [h for h in holes if len(h) >= 3])

    points = sum(len(r) for p in polys for r in p)
    here = os.path.dirname(os.path.abspath(__file__))
    with open(os.path.join(here, "..", "src", "water.ts"), "w") as out:
        out.write(
            "// Central Amsterdam's water, for the backdrop's ground (./city.ts). Written by\n"
            "// play/scripts/water.py; don't edit by hand.\n"
            "//\n"
            "// Source: BGT `waterdeel`, PDOK OGC API Features\n"
            "// (https://api.pdok.nl/lv/bgt/ogc/v1/collections/waterdeel), CC0 1.0.\n"
            "//\n"
            "// Each polygon is its rings, the outer one first and then its holes. A ring is\n"
            "// \"x,y x,y ...\" in whole metres east and north of Dam Square (./track.ts,\n"
            "// ORIGIN), each point after the first as a step from the one before.\n"
            f"// {len(polys)} polygons, {points} points.\n\n"
            "export const WATER: readonly (readonly string[])[] = [\n"
        )
        for p in polys:
            rings = []
            for r in p:
                steps = [f"{r[0][0]},{r[0][1]}"] + [f"{r[i][0] - r[i - 1][0]},{r[i][1] - r[i - 1][1]}" for i in range(1, len(r))]
                rings.append(json.dumps(" ".join(steps)))
            out.write(f"  [{', '.join(rings)}],\n")
        out.write("];\n")
    print(f"{len(polys)} polygons, {points} points", file=sys.stderr)


if __name__ == "__main__":
    main()
