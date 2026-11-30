"""The wall art over the TV bench, and the room's click targets
(docs/apps/h2-web/web-room.md, "The wall art").

room.py calls `hang` for the two pieces and `targets` for the hulls the page
raycasts and outlines (`hull` joins the TV's and the PC's, which room.py
builds beside their parts). Both pictures are drawn here: the GitHub mark from its
outline in MARK, and the plaque's words set in Great Vibes
(fonts/GreatVibes-Regular.ttf, SIL Open Font License 1.1) and rasterised, so
no glyph outline ships in the room's mesh.
"""

import math
import os
import re

import bpy
import numpy as np

import room_kit as k

HERE = os.path.dirname(os.path.abspath(__file__))
FONT = os.path.join(HERE, "fonts", "GreatVibes-Regular.ttf")
# The plaque's second line, in the site's own type so it reads across the room.
PLAIN = os.path.join(HERE, "..", "..", "src", "shared", "fonts", "Michroma-Regular.ttf")

# The plaque's two lines, exactly.
PLAQUE = ("Live · Laugh · Langswitch", "slide your own disc in, we'll do the rest")

# The GitHub mark, 16 units square (GitHub's logo guidelines permit the mark
# as a link to GitHub). M, C and c as in SVG; A is its one arc, flags apart.
MARK = ("M8 0C3.58 0 0 3.58 0 8c0 3.54 2.29 6.53 5.47 7.59.4.07.55-.17.55-.38 0-.19-.01-.82-.01-1.49"
        "-2.01.37-2.53-.49-2.69-.94-.09-.23-.48-.94-.82-1.13-.28-.15-.68-.52-.01-.53.63-.01 1.08.58 1.23.82"
        ".72 1.21 1.87.87 2.33.66.07-.52.28-.87.51-1.07-1.78-.2-3.64-.89-3.64-3.95 0-.87.31-1.59.82-2.15"
        "-.08-.2-.36-1.02.08-2.12 0 0 .67-.21 2.2.82.64-.18 1.32-.27 2-.27.68 0 1.36.09 2 .27 1.53-1.04 2.2-.82 2.2-.82"
        ".44 1.1.16 1.92.08 2.12.51.56.82 1.27.82 2.15 0 3.07-1.87 3.75-3.65 3.95.29.25.54.73.54 1.48"
        " 0 1.07-.01 1.93-.01 2.2 0 .21.15.46.55.38A8.013 8.013 0 0 0 16 8c0-4.42-3.58-8-8-8z")

PALETTE = {"paper": "#efede6", "ink": "#121212", "wood": "#7d6247", "wash": "#ece7da", "script": "#2c2824"}


def hexrgb(s):
    return np.array([int(s[i:i + 2], 16) / 255 for i in (1, 3, 5)], np.float32)


# ---- outlines to pixels ------------------------------------------------

def mark_outline(steps=10):
    """MARK as one closed run of (x, y) points, y down as in SVG."""
    tokens = re.findall(r"[MCcAz]|-?(?:\d+\.\d*|\.\d+|\d+)", MARK)
    pts, at, cmd, i = [], (0.0, 0.0), "", 0
    take = lambda n: [float(t) for t in tokens[i:i + n]]
    while i < len(tokens):
        if tokens[i] in "MCcAz":
            cmd = tokens[i]
            i += 1
            if cmd == "z":
                break
            continue
        if cmd == "M":
            at = tuple(take(2))
            i += 2
            pts.append(at)
        elif cmd in "Cc":
            v = take(6)
            i += 6
            ox, oy = at if cmd == "c" else (0.0, 0.0)
            p1, p2, p3 = (v[0] + ox, v[1] + oy), (v[2] + ox, v[3] + oy), (v[4] + ox, v[5] + oy)
            for s in range(1, steps + 1):
                t = s / steps
                u = 1 - t
                pts.append(tuple(u ** 3 * a + 3 * u * u * t * b + 3 * u * t * t * c + t ** 3 * d for a, b, c, d in zip(at, p1, p2, p3)))
            at = p3
        elif cmd == "A":  # a short arc of the mark's own circle, centred on (8, 8)
            r, _, _, _, _, x, y = take(7)
            i += 7
            a0, a1 = math.atan2(at[1] - 8, at[0] - 8), math.atan2(y - 8, x - 8)
            turn = (a1 - a0 + math.pi) % (2 * math.pi) - math.pi
            for s in range(1, 25):
                a = a0 + turn * s / 24
                pts.append((8 + r * math.cos(a), 8 + r * math.sin(a)))
            at = (x, y)
    return pts


def filled(obj):
    """A curve or text object's fill as triangles, (n, 3, 2), in its own XY; the object is removed."""
    bpy.context.view_layer.update()
    me = bpy.data.meshes.new_from_object(obj.evaluated_get(bpy.context.evaluated_depsgraph_get()))
    me.calc_loop_triangles()
    co = np.empty(len(me.vertices) * 3, np.float32)
    me.vertices.foreach_get("co", co)
    idx = np.empty(len(me.loop_triangles) * 3, np.int32)
    me.loop_triangles.foreach_get("vertices", idx)
    tris = co.reshape(-1, 3)[:, :2][idx.reshape(-1, 3)]
    bpy.data.meshes.remove(me)
    data = obj.data
    bpy.data.objects.remove(obj)
    bpy.data.curves.remove(data)
    return tris


def mark_triangles():
    cu = bpy.data.curves.new("mark", "CURVE")
    cu.dimensions = "2D"
    cu.fill_mode = "BOTH"
    sp = cu.splines.new("POLY")
    pts = mark_outline()
    sp.points.add(len(pts) - 1)
    for p, (x, y) in zip(sp.points, pts):
        p.co = (x, -y, 0, 1)
    sp.use_cyclic_u = True
    return filled(k.link(bpy.data.objects.new("mark", cu)))


def text_triangles(body, font=FONT):
    cu = bpy.data.curves.new("words", "FONT")
    cu.font = bpy.data.fonts.load(font)
    cu.body = body
    cu.resolution_u = 6
    return filled(k.link(bpy.data.objects.new("words", cu)))


def coverage(tris, size, box, over=3, grow=0):
    """How much of each pixel of a (w, h) image the triangles cover, 0 to 1,
    once their bounds are fitted inside `box` = (left, top, width, height)
    in pixels, keeping their shape and centred. Y is up in `tris`. `grow`
    fattens the strokes by that many thirds of a pixel."""
    w, h = size
    lo, hi = tris.reshape(-1, 2).min(0), tris.reshape(-1, 2).max(0)
    scale = min(box[2] / (hi[0] - lo[0]), box[3] / (hi[1] - lo[1])) * over
    cx, cy = (box[0] + box[2] / 2) * over, (box[1] + box[3] / 2) * over
    px = np.empty_like(tris)
    px[..., 0] = (tris[..., 0] - (lo[0] + hi[0]) / 2) * scale + cx
    px[..., 1] = -(tris[..., 1] - (lo[1] + hi[1]) / 2) * scale + cy
    mask = np.zeros((h * over, w * over), bool)
    for a, b, c in px:
        x0, x1 = max(0, int(min(a[0], b[0], c[0]))), min(w * over, int(max(a[0], b[0], c[0])) + 2)
        y0, y1 = max(0, int(min(a[1], b[1], c[1]))), min(h * over, int(max(a[1], b[1], c[1])) + 2)
        if x1 <= x0 or y1 <= y0:
            continue
        ys, xs = np.mgrid[y0:y1, x0:x1].astype(np.float32) + 0.5
        e0 = (b[0] - a[0]) * (ys - a[1]) - (b[1] - a[1]) * (xs - a[0])
        e1 = (c[0] - b[0]) * (ys - b[1]) - (c[1] - b[1]) * (xs - b[0])
        e2 = (a[0] - c[0]) * (ys - c[1]) - (a[1] - c[1]) * (xs - c[0])
        mask[y0:y1, x0:x1] |= ((e0 >= 0) & (e1 >= 0) & (e2 >= 0)) | ((e0 <= 0) & (e1 <= 0) & (e2 <= 0))
    fat = mask.copy()
    for dy in range(-grow, grow + 1):
        for dx in range(-grow, grow + 1):
            if (dx or dy) and dx * dx + dy * dy <= grow * grow:
                fat |= np.roll(mask, (dy, dx), (0, 1))
    return fat.reshape(h, over, w, over).mean((1, 3)).astype(np.float32)


def image_from(name, rgb):
    """A Blender image from a (h, w, 3) array in sRGB, its first row at the top."""
    h, w, _ = rgb.shape
    img = bpy.data.images.new(name, w, h, alpha=False)
    px = np.ones((h, w, 4), np.float32)
    px[..., :3] = rgb[::-1]
    img.pixels.foreach_set(px.ravel())
    img.pack()
    return img


def print_image(size=640):
    """The print: the mark in black on off-white paper, with a thin keyline."""
    a = np.empty((size, size, 3), np.float32)
    a[:] = hexrgb(PALETTE["paper"])
    y, x = np.mgrid[0:size, 0:size]
    edge = np.minimum(np.minimum(x, size - 1 - x), np.minimum(y, size - 1 - y))
    inset = size * 0.085
    a[(edge >= inset) & (edge < inset + 2)] = hexrgb("#b9b6ad")
    ink = coverage(mark_triangles(), (size, size), (size * 0.24, size * 0.24, size * 0.52, size * 0.52))[..., None]
    return a * (1 - ink) + hexrgb(PALETTE["ink"]) * ink


def plaque_image(w=1280, h=576):
    """The plaque: three boards under worn whitewash, the two lines in script."""
    rnd = np.random.default_rng(11)

    def streaks(rows, cols):
        """Noise drawn out along the grain: a small grid stretched to the image."""
        n = rnd.random((rows, cols)).astype(np.float32)
        yi, xi = np.linspace(0, rows - 1, h), np.linspace(0, cols - 1, w)
        y0, x0 = np.floor(yi).astype(int), np.floor(xi).astype(int)
        y1, x1 = np.minimum(y0 + 1, rows - 1), np.minimum(x0 + 1, cols - 1)
        fy, fx = (yi - y0)[:, None], (xi - x0)[None, :]
        return (n[y0][:, x0] * (1 - fx) + n[y0][:, x1] * fx) * (1 - fy) + (n[y1][:, x0] * (1 - fx) + n[y1][:, x1] * fx) * fy

    grain = 0.55 * streaks(h // 3, 14) + 0.45 * streaks(h // 9, 5)
    y, x = np.mgrid[0:h, 0:w].astype(np.float32)
    edge = np.minimum(np.minimum(x, w - 1 - x), np.minimum(y, h - 1 - y))
    wash = np.clip(0.9 + 0.75 * (grain - 0.62), 0.25, 1.0) * np.clip(0.72 + edge / 34.0, 0, 1)
    wood = hexrgb(PALETTE["wood"]) * (0.8 + 0.4 * streaks(h // 2, 9))[..., None]
    a = wood * (1 - wash[..., None]) + hexrgb(PALETTE["wash"]) * wash[..., None]
    for seam in (h / 3, 2 * h / 3):  # the joins between the boards
        a *= (1 - 0.5 * np.exp(-((y - seam) / 1.6) ** 2))[..., None]
    big = coverage(text_triangles(PLAQUE[0]), (w, h), (w * 0.05, h * 0.08, w * 0.9, h * 0.52), grow=4)
    small = coverage(text_triangles(PLAQUE[1].upper(), PLAIN), (w, h), (w * 0.07, h * 0.7, w * 0.86, h * 0.14), grow=2)
    ink = (np.maximum(big, small) * (0.9 + 0.1 * np.clip(wash, 0, 1)))[..., None]
    return a * (1 - ink) + hexrgb(PALETTE["script"]) * ink


# ---- the pieces --------------------------------------------------------

def pictured(name, img, rough):
    m = k.material(name, (0.5, 0.5, 0.5), rough=rough)
    nt = m.node_tree
    uv = nt.nodes.new("ShaderNodeUVMap")
    uv.uv_map = "src"
    tx = nt.nodes.new("ShaderNodeTexImage")
    tx.image = img
    nt.links.new(uv.outputs["UV"], tx.inputs["Vector"])
    nt.links.new(tx.outputs["Color"], nt.nodes["Principled BSDF"].inputs["Base Color"])
    return m


def hang(layout):
    """The print and the plaque on the TV wall (z = 0), from `layout`
    (roomLayout.json, "art"). Returns [(object, atlas weight)] to bake."""
    out = []
    # The print: paper behind glassless black moulding.
    (x, y), (w, h) = layout["github"]["at"], layout["github"]["size"]
    lip = 0.016
    black = k.material("art_frame", (0.02, 0.018, 0.016), rough=0.5, finish="satin")
    out.append((k.picture("art_print", (w - lip * 2, h - lip * 2), (x, y, 0.010), pictured("art_print", image_from("print", print_image()), 0.7)), 1.0))
    out.append((k.frame("art_print_frame", (w, h), (w - lip * 2, h - lip * 2), 0.02, (x, y, 0.022), black, bevel=0.002), 0.5))
    # The plaque: a board proud of the wall, its face painted.
    (x, y), (w, h) = layout["plaque"]["at"], layout["plaque"]["size"]
    wash = k.material("art_wash", tuple(hexrgb(PALETTE["wash"]) ** 2.2 * 0.9), rough=0.85)
    out.append((k.box("art_plaque_board", (w, h, 0.016), (x, y, 0.008), wash, bevel=0.002), 0.4))
    out.append((k.picture("art_plaque", (w - 0.006, h - 0.006), (x, y, 0.0163), pictured("art_plaque", image_from("plaque", plaque_image()), 0.85)), 1.0))
    return out


def hit_material():
    """The one material every click target carries; the page never draws it."""
    return bpy.data.materials.get("hit") or bpy.data.materials.new("hit")


def hull(name, pieces):
    """One click target from solid pieces built where their thing's own parts
    are (each parented as that part is): joined into one mesh named `name`,
    placed in the room's frame, never rendered. The page lights its outline,
    so the pieces follow the thing's silhouette rather than boxing it."""
    bpy.context.view_layer.update()
    o = k.join(pieces, name)
    world = o.matrix_world.copy()
    o.parent = None
    o.matrix_world = world
    o.hide_render = True
    return o


def targets(layout, built=()):
    """The things a pointer can land on that are baked into the room, named
    hit_<target> and never rendered; the page raycasts them and draws its
    hover glow on them. room.py builds the TV's and the PC's beside the parts
    they follow (`built`, made with `hull`); the lamp, the print and the
    plaque are made here."""
    mat = hit_material()
    hulls = list(built)
    lx, _, lz = layout["lamp"]["at"]
    hulls.append(k.lathe("hit_lamp", [(0.0, 0.575), (0.086, 0.575), (0.086, 0.6), (0.045, 0.86), (0.19, 0.915), (0.13, 1.155), (0.0, 1.155)], (lx, 0, lz), mat, segs=24))
    for name in ("github", "plaque", "poster"):
        (x, y), (w, h) = layout["art"][name]["at"], layout["art"][name]["size"]
        hulls.append(k.box("hit_" + name, (w, h, 0.024), (x, y, 0.012), mat, bevel=0.003))
    for o in hulls:
        o.hide_render = True
    return hulls
