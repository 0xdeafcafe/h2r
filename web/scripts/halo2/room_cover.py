"""The cover on the room's Halo 2 game case, drawn here (docs/apps/h2-web/web-room-cover.md,
"The cover"). Nothing is loaded: no scan, no font, no picture of the game.

`cover()` returns a (760, 540, 3) array in sRGB, its first row at the top: a
green header band, a ringed planet against a dusk of blue and amber, and the
words HALO 2 in letters built from the strokes in GLYPHS. web/scripts/halo2/room.py
bakes it into the `case` atlas and writes it as cover.webp for the dashboard's
picture orb (web/src/halo2/dashboard.ts).
"""

import math

import numpy as np

W, H, BAND = 540, 760, 70

PALETTE = {
    "band": ("#a6e61a", "#4f9a14"),
    "sky": ("#04070f", "#0c2038", "#1d4664", "#b8642a"),
    "sun": "#ffb45a",
    "planet": ("#03060c", "#16324c"),
    "limb": "#ffd9a0",
    "ring": "#f3e7cf",
    "ringShade": "#3f6f8f",
    "ink": "#f4ead6",
    "rule": "#c98a3c",
}


def rgb(s):
    return np.array([int(s[i:i + 2], 16) / 255 for i in (1, 3, 5)], np.float32)


def arc(cx, cy, rx, ry, a0, a1, n=28):
    """Points of an ellipse's arc; angles in turns, 0 at the right, clockwise on the page."""
    return [(cx + rx * math.cos(2 * math.pi * (a0 + (a1 - a0) * i / n)), cy + ry * math.sin(2 * math.pi * (a0 + (a1 - a0) * i / n))) for i in range(n + 1)]


# Each letter: its width and its strokes, in units of the cap height, y down.
GLYPHS = {
    "H": (0.74, [[(0, 0), (0, 1)], [(0.74, 0), (0.74, 1)], [(0, 0.5), (0.74, 0.5)]]),
    "A": (0.86, [[(0, 1), (0.43, 0), (0.86, 1)], [(0.2, 0.68), (0.66, 0.68)]]),
    "L": (0.6, [[(0, 0), (0, 1), (0.6, 1)]]),
    "O": (0.92, [arc(0.46, 0.5, 0.46, 0.5, 0, 1, 48)]),
    "2": (0.7, [arc(0.35, 0.3, 0.32, 0.3, 0.5, 1.12, 24) + [(0.02, 1), (0.7, 1)]]),
    " ": (0.42, []),
}


def segment_distance(x, y, a, b):
    ax, ay = a
    bx, by = b
    dx, dy = bx - ax, by - ay
    t = np.clip(((x - ax) * dx + (y - ay) * dy) / max(dx * dx + dy * dy, 1e-9), 0, 1)
    return np.hypot(x - ax - t * dx, y - ay - t * dy)


def word(x, y, text, left, top, cap, weight, gap):
    """How much of each pixel the word's strokes cover, 0 to 1."""
    d = np.full(x.shape, 1e9, np.float32)
    at = left
    for ch in text:
        width, strokes = GLYPHS[ch]
        for stroke in strokes:
            for a, b in zip(stroke, stroke[1:]):
                d = np.minimum(d, segment_distance(x, y, (at + a[0] * cap, top + a[1] * cap), (at + b[0] * cap, top + b[1] * cap)))
        at += (width + gap) * cap
    return np.clip(weight / 2 - d + 0.5, 0, 1)


def word_width(text, cap, gap):
    return sum(GLYPHS[ch][0] + gap for ch in text) * cap - gap * cap


def mix(a, b, t):
    return a + (b - a) * t[..., None]


def cover():
    y, x = np.mgrid[0:H, 0:W].astype(np.float32)
    P = PALETTE

    # The dusk: near black overhead, blue, then amber low down.
    t = np.clip((y - BAND) / (H - BAND), 0, 1)
    s0, s1, s2, s3 = (rgb(c) for c in P["sky"])
    a = mix(s0, s1, np.clip(t / 0.45, 0, 1))
    a = mix(a, s2, np.clip((t - 0.45) / 0.3, 0, 1))
    a = mix(a, s3, np.clip((t - 0.72) / 0.28, 0, 1) ** 1.6)

    # Stars, thinning toward the glow.
    rng = np.random.default_rng(2)
    for _ in range(170):
        sx, sy, sr = rng.uniform(0, W), rng.uniform(BAND, H * 0.7), rng.uniform(0.5, 1.5)
        a += (np.clip(sr - np.hypot(x - sx, y - sy) + 0.5, 0, 1) * rng.uniform(0.25, 0.9) * (1 - sy / H))[..., None] * rgb("#dfeaff")

    # The planet and the light behind its upper right edge.
    px, py, pr = 250.0, 372.0, 132.0
    lx, ly = px + pr * 0.62, py - pr * 0.62
    away = np.hypot(x - lx, y - ly)
    a += (np.exp(-away / 130) * 0.6)[..., None] * rgb(P["sun"])
    a += (np.exp(-(away / 34) ** 2) * 0.9)[..., None] * rgb("#fff4dc")
    dist = np.hypot(x - px, y - py)
    inside = np.clip(pr - dist + 0.5, 0, 1)
    toward = ((x - px) * 0.707 - (y - py) * 0.707) / pr
    body = mix(rgb(P["planet"][0]), rgb(P["planet"][1]), np.clip(toward * 0.5 + 0.25, 0, 1))
    limb = np.clip(1 - (pr - dist) / 9, 0, 1) * np.clip(toward * 1.6 - 0.2, 0, 1)
    body = body + limb[..., None] ** 1.5 * rgb(P["limb"])

    # The ring: an ellipse about the planet, tilted; its far half behind the planet.
    tilt = -0.42
    c, s = math.cos(tilt), math.sin(tilt)
    u, v = (x - px) * c + (y - py) * s, -(x - px) * s + (y - py) * c
    rad = np.hypot(u / 262, v / 62)
    ring = np.zeros_like(x)
    for at_, half, level in ((1.0, 0.03, 1.0), (0.9, 0.012, 0.55), (0.82, 0.03, 0.4), (0.7, 0.008, 0.3)):
        ring = np.maximum(ring, np.clip((half - np.abs(rad - at_)) * 262 / 2 + 0.5, 0, 1) * level)
    near = v > 0
    shade = 1 - 0.75 * np.clip(1 - np.hypot(u + 60, v - 30) / 190, 0, 1) * near
    ring_colour = mix(rgb(P["ringShade"]), rgb(P["ring"]), np.clip(0.5 + u / 420, 0, 1)) * shade[..., None]
    a = mix(a, ring_colour, ring * ~near)
    a = mix(a, body, inside)
    a = mix(a, ring_colour, ring * near)

    # Two orbits and their moons.
    for rx, ry, mx in ((330, 96, 0.36), (410, 150, 0.61)):
        orbit = np.hypot(u / rx, v / ry)
        line = np.clip((0.004 - np.abs(orbit - 1)) * rx / 2 + 0.5, 0, 1) * 0.28 * (dist > pr + 2)
        a = mix(a, rgb(P["ring"]), line)
        ang = 2 * math.pi * mx
        ou, ov = rx * math.cos(ang), ry * math.sin(ang)
        mxp, myp = px + ou * c - ov * s, py + ou * s + ov * c
        a = mix(a, rgb(P["limb"]), np.clip(5.5 - np.hypot(x - mxp, y - myp) + 0.5, 0, 1))

    # The words, with a rule each side.
    cap, gap, weight = 62.0, 0.26, 10.5
    wide = word_width("HALO 2", cap, gap)
    left, top = (W - wide) / 2, 604.0
    drop = word(x - 3, y - 4, "HALO 2", left, top, cap, weight + 4, gap)
    a = a * (1 - 0.55 * drop)[..., None]
    ink = word(x, y, "HALO 2", left, top, cap, weight, gap)
    a = mix(a, mix(rgb(P["ink"]), rgb(P["rule"]), np.clip((y - top) / cap, 0, 1) * 0.35), ink)
    rule = (np.abs(y - (top + cap + 30)) < 1.2) & (np.abs(x - W / 2) < wide / 2) & (np.abs(x - W / 2) > 16)
    a[rule] = rgb(P["rule"])
    a = mix(a, rgb(P["rule"]), np.clip(5 - np.hypot(x - W / 2, y - (top + cap + 30)) + 0.5, 0, 1))

    # The case's band across the top.
    b0, b1 = (rgb(c) for c in P["band"])
    band = mix(b0, b1, np.clip(y / BAND, 0, 1))
    band = band * (1 - 0.3 * np.clip(1 - np.abs(y - (BAND - 9)) / 1.5, 0, 1))[..., None]
    band = band + (np.clip(1 - np.abs(y - 6) / 2.5, 0, 1) * 0.25)[..., None]
    a = np.where((y < BAND)[..., None], band, a)
    a = a * (1 - 0.5 * np.clip(1 - np.abs(y - BAND - 3) / 5, 0, 1) * (y >= BAND))[..., None]
    return np.clip(a, 0, 1).astype(np.float32)
