"""Build the site's Xbox room, bake its light and write what the page loads
(docs/apps/h2-web/web-room.md).

    blender -b --python web/scripts/halo2/room.py -- --out DIR --xbox DIR/xbox.glb \
        [--cover PICTURE] [--bake] [--stills --screen-nodisc A.png --screen-disc B.png]

The room is modelled here from primitives and procedural materials; the
game case's cover is drawn by room_cover.py, and the wall art and the click
targets by room_art.py. Nothing is downloaded. --cover puts a picture of the
owner's own on the case instead. Its measurements come from
web/src/halo2/roomLayout.json. web/scripts/halo2/room-build.mjs runs every step.

--bake writes, for web/scripts/halo2/room-pack.mjs:
  DIR/room.gltf (+ .bin)   the room's meshes, one unique UV set, materials
                           named <group>.<finish>; the nodes screen, tv_led and
                           pc_screen; the click targets hit_<target> (room_art.py)
  DIR/<group>-a.png        the room's own light times surface colour
  DIR/<group>-b.png        the light of a white TV screen alone
  DIR/env.webp             what the console reflects (equirectangular)
  DIR/cover.webp           the game case's cover, for the dashboard's picture orb
--stills writes DIR/still-<state>-<shape>.webp, the page's fallback frames.
--look writes DIR/look-<view>.png, a quick frame for tuning the lighting.
"""

import argparse
import json
import math
import os
import sys

import bmesh
import bpy
import numpy as np

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import room_art  # noqa: E402
import room_cover  # noqa: E402
import room_kit as k  # noqa: E402

HERE = os.path.dirname(os.path.abspath(__file__))
LAYOUT = json.load(open(os.path.join(HERE, "..", "..", "src", "halo2", "roomLayout.json")))
RW, RD, RH = 5.0, 4.6, 2.5
BENCH_TOP = 0.5
ATLAS = {"shell": 2048, "furn": 2048, "case": 1024, "art": 1024}
TV_ATLAS = {"shell": 1024, "furn": 1024, "case": 256, "art": 256}

# The room's own light (docs/apps/h2-web/web-room.md, "The light"): colour, then
# watts. The table lamp is the key and pools around itself; a second shaded
# lamp behind the viewer only lifts the dark, and the dusk in the window only
# rims the left of the room, so the TV's and the PC's screens draw the eye.
LIGHT = {
    "lamp": ((1.0, 0.52, 0.22), 110.0),
    "fill": ((1.0, 0.6, 0.32), 8.0),
    "window": ((0.36, 0.44, 1.0), 1.6),
    "shade": 5.0,
    "sky": 0.8,
    "fstop": 1.6,
    # The display look; web/src/halo2/roomGrade.ts repeats it from room_look.py's table.
    "look": "AgX - Punchy",
}

BAKED = []    # every mesh that goes into an atlas
EMITTERS = []  # (material, strength) for surfaces that glow in the room's own light


def tag(obj, grp, weight=1.0):
    obj["bake"] = grp
    obj["w"] = weight
    BAKED.append(obj)
    return obj


def tagged(objs, grp, weight=1.0):
    for o in objs:
        tag(o, grp, weight)
    return objs


# ---- images drawn here -------------------------------------------------

def image_from(name, rgb):
    """A Blender image from a (h, w, 3) array in sRGB, its first row at the top."""
    h, w, _ = rgb.shape
    img = bpy.data.images.new(name, w, h, alpha=False)
    px = np.ones((h, w, 4), np.float32)
    px[..., :3] = rgb[::-1]
    img.pixels.foreach_set(px.ravel())
    img.pack()
    return img


def hexrgb(s):
    return np.array([int(s[i:i + 2], 16) / 255 for i in (1, 3, 5)], np.float32)


def rug_image():
    w, h = 1024, 640
    a = np.empty((h, w, 3), np.float32)
    a[:] = hexrgb("#5a211e")
    y, x = np.mgrid[0:h, 0:w]

    def border(inset, width, colour):
        edge = np.minimum(np.minimum(x - inset, w - 1 - inset - x), np.minimum(y - inset, h - 1 - inset - y))
        a[(edge >= 0) & (edge < width)] = hexrgb(colour)

    border(30, 10, "#b89a6c")
    border(60, 22, "#2f4a3c")
    gx, gy = (x - 130) % 52, (y - 126) % 52
    lattice = (np.abs(gx - 26) + np.abs(gy - 26) < 9) & (x > 110) & (x < 914) & (y > 106) & (y < 534)
    a[lattice] = hexrgb("#a8895c")
    oval = ((x - 512) / 150.0) ** 2 + ((y - 320) / 96.0) ** 2
    a[oval < 1] = hexrgb("#2f4a3c")
    a[oval < 0.38] = hexrgb("#9c6f3e")
    return image_from("rug", a)


def poster_image():
    """The poster on the wall left of the TV: our drawing, or --poster's picture."""
    if POSTER:
        return image_from("poster", own_picture(POSTER, 512, 720, "--poster"))
    w, h = 512, 720
    y, x = np.mgrid[0:h, 0:w].astype(np.float32)
    t = (y / h)[..., None]
    top, mid, low = hexrgb("#0b1830"), hexrgb("#274a6a"), hexrgb("#d59a5a")
    a = np.where(t < 0.6, top + (mid - top) * (t / 0.6), mid + (low - mid) * ((t - 0.6) / 0.4)).astype(np.float32)
    # A ring seen edge-on, tilted: the part of an ellipse's outline above a chord.
    c, s = math.cos(-0.5), math.sin(-0.5)
    u, v = (x - 256) * c + (y - 300) * s, -(x - 256) * s + (y - 300) * c
    r = np.sqrt((u / 330) ** 2 + (v / 120) ** 2)
    arc = (np.abs(r - 1) < 0.045) & (v < 40)
    a[arc] = hexrgb("#e9e2cf")
    a[(np.abs(r - 1) < 0.018) & (v < 34)] = hexrgb("#284632")
    return image_from("poster", a)


COVER = ""  # --cover: a picture file for the case, in place of room_cover.py's drawing
POSTER = ""  # --poster: a picture file for the framed poster, in place of our drawing


def own_cover(path):
    """A picture file as the case's front (540 by 760)."""
    return own_picture(path, room_cover.W, room_cover.H, "--cover")


def own_picture(path, W, H, flag):
    """A picture file scaled to cover W by H and cropped about its middle, in
    sRGB, its first row at the top."""
    img = bpy.data.images.load(path)
    w, h = img.size
    if not w or not h:
        raise SystemExit(f"{flag}: {path} is not a picture Blender can read")
    scale = max(W / w, H / h)
    img.scale(max(W, round(w * scale)), max(H, round(h * scale)))
    w, h = img.size
    px = np.empty(w * h * 4, np.float32)
    img.pixels.foreach_get(px)
    linear = img.is_float
    bpy.data.images.remove(img)
    a = px.reshape(h, w, 4)[::-1, :, :3]
    x0, y0 = (w - W) // 2, (h - H) // 2
    a = np.ascontiguousarray(a[y0:y0 + H, x0:x0 + W])
    return srgb(a).astype(np.float32) if linear else np.clip(a, 0, 1)


def cover_image():
    """The Halo 2 keep case's front: room_cover.py's drawing, or --cover's picture."""
    return image_from("cover", own_cover(COVER) if COVER else room_cover.cover())


def save_cover(path):
    """The same cover as a file, for the dashboard's picture orb."""
    img = cover_image()
    img.filepath_raw = path
    img.file_format = "WEBP"
    img.save()
    bpy.data.images.remove(img)


# ---- materials ---------------------------------------------------------

def world_coords(m):
    """Texture coordinates in the room's frame, so joining meshes moves no grain."""
    tc = m.node_tree.nodes.new("ShaderNodeTexCoord")
    tc.object = bpy.data.objects["tex_origin"]
    return tc.outputs["Object"]


def mixer(nt, blend="MIX"):
    """A colour Mix node: factor is input 0, the colours inputs 6 and 7, the result output 2."""
    mix = nt.nodes.new("ShaderNodeMix")
    mix.data_type = "RGBA"
    mix.blend_type = blend
    return mix


def grain(m, base, dark, stretch, strength=1.0, bump=0.0):
    """Wood: a base colour pulled toward `dark` by noise stretched along the grain."""
    nt = m.node_tree
    p = nt.nodes["Principled BSDF"]
    mp = nt.nodes.new("ShaderNodeMapping")
    mp.inputs["Scale"].default_value = stretch
    nt.links.new(world_coords(m), mp.inputs["Vector"])
    nz = nt.nodes.new("ShaderNodeTexNoise")
    nz.inputs["Scale"].default_value = 6.0
    nz.inputs["Detail"].default_value = 6.0
    nz.inputs["Roughness"].default_value = 0.62
    nt.links.new(mp.outputs["Vector"], nz.inputs["Vector"])
    mix = mixer(nt)
    mix.inputs[6].default_value = (*base, 1)
    mix.inputs[7].default_value = (*dark, 1)
    ramp = nt.nodes.new("ShaderNodeMapRange")
    ramp.inputs["From Min"].default_value = 0.35
    ramp.inputs["From Max"].default_value = 0.75
    ramp.inputs["To Max"].default_value = strength
    nt.links.new(nz.outputs["Fac"], ramp.inputs["Value"])
    nt.links.new(ramp.outputs["Result"], mix.inputs[0])
    nt.links.new(mix.outputs[2], p.inputs["Base Color"])
    if bump:
        bp = nt.nodes.new("ShaderNodeBump")
        bp.inputs["Strength"].default_value = bump
        bp.inputs["Distance"].default_value = 0.002
        nt.links.new(nz.outputs["Fac"], bp.inputs["Height"])
        nt.links.new(bp.outputs["Normal"], p.inputs["Normal"])
    return mix


def planks(m):
    """Laminate: boards 1.2 m by 19 cm running across the room, two tones."""
    nt = m.node_tree
    mix = grain(m, (0.40, 0.23, 0.11), (0.27, 0.14, 0.065), (0.6, 22.0, 1.0), strength=0.8)
    br = nt.nodes.new("ShaderNodeTexBrick")
    br.offset = 0.5
    br.inputs["Scale"].default_value = 1.0
    br.inputs["Brick Width"].default_value = 1.2
    br.inputs["Row Height"].default_value = 0.19
    br.inputs["Mortar Size"].default_value = 0.0015
    br.inputs["Color1"].default_value = (1.0, 1.0, 1.0, 1)
    br.inputs["Color2"].default_value = (0.82, 0.8, 0.78, 1)
    br.inputs["Mortar"].default_value = (0.35, 0.3, 0.25, 1)
    nt.links.new(world_coords(m), br.inputs["Vector"])
    mul = mixer(nt, "MULTIPLY")
    mul.inputs[0].default_value = 1.0
    nt.links.new(mix.outputs[2], mul.inputs[6])
    nt.links.new(br.outputs["Color"], mul.inputs[7])
    nt.links.new(mul.outputs[2], nt.nodes["Principled BSDF"].inputs["Base Color"])


def speckle(m, scale, bump):
    """A fine surface: woodchip paper, cloth."""
    nt = m.node_tree
    nz = nt.nodes.new("ShaderNodeTexNoise")
    nz.inputs["Scale"].default_value = scale
    nz.inputs["Detail"].default_value = 3.0
    nt.links.new(world_coords(m), nz.inputs["Vector"])
    bp = nt.nodes.new("ShaderNodeBump")
    bp.inputs["Strength"].default_value = bump
    bp.inputs["Distance"].default_value = 0.003
    nt.links.new(nz.outputs["Fac"], bp.inputs["Height"])
    nt.links.new(bp.outputs["Normal"], nt.nodes["Principled BSDF"].inputs["Normal"])


def pictured(m, img):
    nt = m.node_tree
    uv = nt.nodes.new("ShaderNodeUVMap")
    uv.uv_map = "src"
    tx = nt.nodes.new("ShaderNodeTexImage")
    tx.image = img
    tx.name = "source"
    nt.links.new(uv.outputs["UV"], tx.inputs["Vector"])
    nt.links.new(tx.outputs["Color"], nt.nodes["Principled BSDF"].inputs["Base Color"])


def glow(m, strength):
    EMITTERS.append((m, strength))
    return m


def materials():
    M = {}
    add = lambda name, *a, **kw: M.setdefault(name, k.material(name, *a, **kw))
    speckle(add("wall", (0.62, 0.45, 0.27), rough=0.9), 220.0, 0.25)
    add("ceiling", (0.74, 0.68, 0.58), rough=0.95)
    planks(add("floor", (0.5, 0.32, 0.17), rough=0.35, finish="gloss"))
    add("trim", (0.66, 0.59, 0.48), rough=0.5, finish="satin")
    grain(add("walnut", (0.17, 0.08, 0.034), rough=0.4, finish="satin"), (0.17, 0.08, 0.034), (0.075, 0.033, 0.014), (1.2, 26.0, 26.0), 0.8)
    grain(add("walnut_dark", (0.07, 0.033, 0.015), rough=0.6), (0.07, 0.033, 0.015), (0.035, 0.016, 0.008), (1.2, 26.0, 26.0), 0.7)
    add("silver", (0.44, 0.43, 0.41), rough=0.42, finish="satin")
    add("silver_dark", (0.2, 0.195, 0.19), rough=0.55, finish="satin")
    add("tv_face", (0.075, 0.07, 0.064), rough=0.45, finish="satin")
    add("beige", (0.62, 0.55, 0.42), rough=0.55, finish="satin")
    add("beige_dark", (0.4, 0.35, 0.26), rough=0.65)
    glow(add("led_green", (0.0, 0.02, 0.0), rough=0.4, emit=(0.1, 1.0, 0.05)), 8.0)
    glow(add("led_amber", (0.02, 0.01, 0.0), rough=0.4, emit=(1.0, 0.45, 0.03)), 8.0)
    add("chrome", (0.55, 0.55, 0.57), rough=0.25, metal=0.6, finish="gloss")
    add("plastic_dark", (0.025, 0.025, 0.028), rough=0.6)
    add("grille", (0.012, 0.012, 0.014), rough=0.8)
    add("glass_dark", (0.015, 0.02, 0.025), rough=0.08, finish="gloss")
    add("tube", (0.012, 0.014, 0.013), rough=0.15)
    speckle(add("cloth", (0.3, 0.16, 0.065), rough=1.0), 400.0, 0.4)
    speckle(add("cloth_office", (0.15, 0.16, 0.2), rough=1.0), 500.0, 0.35)
    speckle(add("cushion_red", (0.4, 0.09, 0.05), rough=1.0), 300.0, 0.4)
    speckle(add("cushion_ochre", (0.52, 0.32, 0.08), rough=1.0), 300.0, 0.4)
    add("ceramic", (0.08, 0.24, 0.22), rough=0.2, finish="gloss")
    glow(add("shade", (0.85, 0.7, 0.48), rough=1.0, emit=(1.0, 0.5, 0.2)), LIGHT["shade"])
    add("leaf", (0.035, 0.14, 0.03), rough=0.45, finish="satin")
    add("pot", (0.42, 0.17, 0.08), rough=0.85)
    add("soil", (0.03, 0.02, 0.015), rough=1.0)
    add("curtain", (0.38, 0.14, 0.09), rough=1.0)
    add("lead", (0.01, 0.01, 0.01), rough=0.5)
    add("case_green", (0.11, 0.40, 0.03), rough=0.3, finish="gloss")
    add("case_dark", (0.02, 0.02, 0.025), rough=0.4, finish="satin")
    add("case_blue", (0.04, 0.09, 0.3), rough=0.4, finish="satin")
    add("case_white", (0.7, 0.7, 0.68), rough=0.5, finish="satin")
    add("paper", (0.82, 0.8, 0.72), rough=0.8)
    add("tissue", (0.86, 0.86, 0.84), rough=0.95)
    add("tissue_box", (0.08, 0.22, 0.32), rough=0.45, finish="satin")
    add("jack_yellow", (0.8, 0.6, 0.02), rough=0.4)
    add("jack_red", (0.6, 0.03, 0.02), rough=0.4)
    add("frame_black", (0.02, 0.018, 0.016), rough=0.5, finish="satin")
    pictured(add("rug", (0.3, 0.1, 0.1), rough=1.0), rug_image())
    pictured(add("poster", (0.2, 0.3, 0.4), rough=0.6), poster_image())
    pictured(add("cover", (0.2, 0.2, 0.2), rough=0.25, finish="gloss"), cover_image())
    # The window's dusk: deep blue overhead down to an orange horizon.
    sky = add("sky", (0, 0, 0), rough=1.0, emit=(0.2, 0.3, 0.7))
    nt = sky.node_tree
    sep = nt.nodes.new("ShaderNodeSeparateXYZ")
    nt.links.new(world_coords(sky), sep.inputs["Vector"])
    rng = nt.nodes.new("ShaderNodeMapRange")
    rng.inputs["From Min"].default_value = 0.95
    rng.inputs["From Max"].default_value = 2.05
    nt.links.new(sep.outputs["Z"], rng.inputs["Value"])
    ramp = nt.nodes.new("ShaderNodeValToRGB")
    stops = [(0.0, (0.82, 0.32, 0.09)), (0.18, (0.45, 0.14, 0.09)), (0.45, (0.045, 0.07, 0.2)), (1.0, (0.008, 0.016, 0.07))]
    e = ramp.color_ramp.elements
    e[0].position, e[0].color = stops[0][0], (*stops[0][1], 1)
    e[1].position, e[1].color = stops[-1][0], (*stops[-1][1], 1)
    for pos, col in stops[1:-1]:
        el = e.new(pos)
        el.color = (*col, 1)
    nt.links.new(rng.outputs["Result"], ramp.inputs["Fac"])
    nt.links.new(ramp.outputs["Color"], nt.nodes["Principled BSDF"].inputs["Emission Color"])
    glow(sky, LIGHT["sky"])
    # The picture tube: black in the room's own light, white for the TV's.
    M["screen"] = k.material("screen", (0.01, 0.012, 0.011), rough=0.12, emit=(1, 1, 1), emit_strength=0.0)
    M["led"] = k.material("led", (0.05, 0.0, 0.0), rough=0.4)
    # The PC monitor's glass, a sheet the page draws on; asleep in the bake.
    M["pc_screen"] = k.material("pc_screen", (0.015, 0.02, 0.025), rough=0.08)
    return M


# ---- the room ----------------------------------------------------------

def shell(M):
    x0, x1 = -RW / 2, RW / 2
    q = lambda name, c, mat, f, w=1.0: tag(k.quad(name, c, M[mat], f), "shell", w)
    q("floor", [(x0, 0, 0), (x1, 0, 0), (x1, 0, RD), (x0, 0, RD)], "floor", (0, 1, 0), 1.2)
    q("ceiling", [(x0, RH, 0), (x1, RH, 0), (x1, RH, RD), (x0, RH, RD)], "ceiling", (0, -1, 0), 0.3)
    q("wall_tv", [(x0, 0, 0), (x1, 0, 0), (x1, RH, 0), (x0, RH, 0)], "wall", (0, 0, 1), 1.4)
    q("wall_right", [(x1, 0, 0), (x1, 0, RD), (x1, RH, RD), (x1, RH, 0)], "wall", (-1, 0, 0), 0.5)
    q("wall_back", [(x0, 0, RD), (x1, 0, RD), (x1, RH, RD), (x0, RH, RD)], "wall", (0, 0, -1), 0.12)
    # The left wall around its window, the reveal, and the dusk beyond.
    z0, z1, y0, y1 = 0.75, 1.95, 0.95, 2.05
    for name, zs, ys in (("l_near", (0, z0), (0, RH)), ("l_far", (z1, RD), (0, RH)), ("l_under", (z0, z1), (0, y0)), ("l_over", (z0, z1), (y1, RH))):
        q(name, [(x0, ys[0], zs[0]), (x0, ys[0], zs[1]), (x0, ys[1], zs[1]), (x0, ys[1], zs[0])], "wall", (1, 0, 0), 0.8)
    xr = x0 - 0.1
    q("rev_sill", [(xr, y0, z0), (x0, y0, z0), (x0, y0, z1), (xr, y0, z1)], "trim", (0, 1, 0), 0.8)
    q("rev_head", [(xr, y1, z0), (x0, y1, z0), (x0, y1, z1), (xr, y1, z1)], "wall", (0, -1, 0), 0.5)
    q("rev_near", [(xr, y0, z0), (x0, y0, z0), (x0, y1, z0), (xr, y1, z0)], "wall", (0, 0, 1), 0.5)
    q("rev_far", [(xr, y0, z1), (x0, y0, z1), (x0, y1, z1), (xr, y1, z1)], "wall", (0, 0, -1), 0.5)
    q("sky", [(xr - 0.02, y0 - 0.1, z0 - 0.1), (xr - 0.02, y0 - 0.1, z1 + 0.1), (xr - 0.02, y1 + 0.1, z1 + 0.1), (xr - 0.02, y1 + 0.1, z0 - 0.1)], "sky", (1, 0, 0), 0.6)
    zc, yc = (z0 + z1) / 2, (y0 + y1) / 2
    bars = [((0.04, 0.05, z1 - z0), (xr + 0.04, y0 + 0.025, zc)), ((0.04, 0.05, z1 - z0), (xr + 0.04, y1 - 0.025, zc)),
            ((0.04, y1 - y0, 0.05), (xr + 0.04, yc, z0 + 0.025)), ((0.04, y1 - y0, 0.05), (xr + 0.04, yc, z1 - 0.025)),
            ((0.035, y1 - y0, 0.035), (xr + 0.04, yc, zc)), ((0.035, 0.035, z1 - z0), (xr + 0.04, yc + 0.12, zc)),
            ((0.16, 0.03, z1 - z0 + 0.12), (x0 + 0.05, y0 - 0.015, zc))]
    tagged([k.box("window_bar", s, at, M["trim"]) for s, at in bars], "shell", 0.8)
    for z in (z0 - 0.14, z1 + 0.14):  # curtains, drawn back
        for i in range(5):
            tag(k.cylinder("curtain", 0.04, 1.6, (x0 + 0.07 + (i % 2) * 0.025, 1.36, z + (i - 2) * 0.058), M["curtain"], segs=10, radius2=0.032), "shell", 0.6)
    tag(k.cylinder("curtain_rod", 0.012, 1.9, (x0 + 0.08, 2.18, zc), M["chrome"], axis="z", segs=12), "shell", 0.6)
    tag(k.box("skirt_tv", (RW, 0.08, 0.014), (0, 0.04, 0.007), M["trim"]), "shell", 0.8)
    tag(k.box("skirt_left", (0.014, 0.08, RD), (x0 + 0.007, 0.04, RD / 2), M["trim"]), "shell", 0.5)
    tag(k.box("skirt_right", (0.014, 0.08, RD), (x1 - 0.007, 0.04, RD / 2), M["trim"]), "shell", 0.3)
    # The rug, and our own poster.
    tag(k.box("rug_body", (2.6, 0.012, 1.7), (0.3, 0.006, 1.9), M["curtain"], bevel=0.004), "shell", 0.6)
    tag(k.picture("rug_top", (2.6, 1.7), (0.3, 0.0125, 1.9), M["rug"], facing="up"), "shell", 1.3)
    tag(k.picture("poster", (0.5, 0.7), (-1.42, 1.68, 0.012), M["poster"]), "shell", 1.6)
    tag(k.frame("poster_frame", (0.54, 0.74), (0.5, 0.7), 0.016, (-1.42, 1.68, 0.018), M["frame_black"]), "shell", 1.0)
    if not POSTER:  # our own poster carries the mark; a picture of yours stands alone
        tag(k.text("poster_word", "H2R", 0.07, (-1.42, 1.42, 0.0128), M["paper"]), "shell", 1.5)


def bench(M):
    g = k.group("bench", (0.25, 0, 0.30))
    W, D = 2.1, 0.58
    parts = [k.box("bench_top", (W, 0.035, D), (0, BENCH_TOP - 0.0175, 0), M["walnut"], bevel=0.004, parent=g)]
    tag(parts[0], "furn", 2.2)
    rest = [k.box("bench_floor", (W - 0.06, 0.03, D - 0.02), (0, 0.085, 0), M["walnut"], parent=g),
            k.box("bench_back", (W - 0.06, 0.38, 0.012), (0, 0.275, -D / 2 + 0.016), M["walnut_dark"], parent=g),
            k.box("bench_mid", (0.75, 0.022, D - 0.06), (-0.645, 0.28, -0.01), M["walnut"], parent=g)]
    for x in (-W / 2 + 0.015, W / 2 - 0.015, -0.255):
        rest.append(k.box("bench_side", (0.03, 0.385, D - 0.02), (x, 0.29, 0), M["walnut"], parent=g))
    for x in (-W / 2 + 0.07, W / 2 - 0.07):
        for z in (-D / 2 + 0.07, D / 2 - 0.07):
            rest.append(k.cylinder("bench_leg", 0.02, 0.07, (x, 0.035, z), M["frame_black"], segs=16, radius2=0.014, parent=g))
    # The right bay's tambour doors: upright slats over a dark board.
    rest.append(k.box("bench_door", (1.26, 0.37, 0.008), (0.39, 0.285, D / 2 - 0.034), M["walnut_dark"], parent=g))
    for i in range(26):
        rest.append(k.box("bench_slat", (0.03, 0.37, 0.014), (-0.24 + 0.0242 + i * 0.04846, 0.285, D / 2 - 0.022), M["walnut"], parent=g))
    # The left bay: a DVD player on the shelf, tapes under it.
    rest.append(k.box("dvd", (0.43, 0.055, 0.3), (-0.66, 0.3185, 0.02), M["silver"], bevel=0.003, parent=g))
    rest.append(k.box("dvd_tray", (0.15, 0.014, 0.004), (-0.74, 0.325, 0.1705), M["plastic_dark"], parent=g))
    rest.append(k.box("dvd_window", (0.1, 0.02, 0.004), (-0.56, 0.322, 0.1705), M["glass_dark"], parent=g))
    for i in range(8):
        rest.append(k.box("tape", (0.105, 0.028, 0.19), (-0.86 + (i // 5) * 0.2 + (i % 2) * 0.012, 0.114 + (i % 5) * 0.0285, 0.06 - (i % 3) * 0.01),
                          M[("case_dark", "case_white", "case_blue")[i % 3]], bevel=0.002, parent=g))
    tagged(rest, "furn", 1.0)


def television(M):
    """An early-2000s 27-inch flat-tube set, charcoal with a grey shell, built around the
    picture's place in roomLayout.json. Returns the tube's face and the lamp."""
    tv = LAYOUT["tv"]
    sw, sh = LAYOUT["screen"]["size"]
    sx, sy, sz = LAYOUT["screen"]["centre"]
    g = k.group("tv", tv["at"], tv["turn"])
    ow, oh = sw + 0.024, sh + 0.024
    W, H, front = 0.702, 0.55, 0.24
    cy = (0.015 + H) / 2
    parts = [k.frame("tv_bezel", (W, H - 0.015), (ow, oh), 0.07, (0, cy, front), M["tv_face"], bevel=0.005, drop=sy - cy, parent=g)]
    tag(parts[0], "furn", 2.4)
    rest = [k.frame("tv_lip", (ow, oh), (sw, sh), 0.004, (0, sy, sz + 0.0085), M["plastic_dark"], parent=g),
            k.box("tv_shell", (0.66, 0.5, 0.37), (0, 0.275, -0.015), M["silver_dark"], bevel=0.012, taper=(0.7, 0.78), parent=g),
            k.box("tv_plinth", (0.6, 0.015, 0.34), (0, 0.0075, 0.03), M["plastic_dark"], parent=g),
            k.box("tv_badge", (0.07, 0.011, 0.002), (0, 0.086, front + 0.001), M["chrome"], parent=g),
            k.cylinder("tv_power", 0.011, 0.004, (0.285, 0.06, front + 0.001), M["silver_dark"], axis="z", segs=24, parent=g),
            k.box("tv_flap", (0.3, 0.0012, 0.001), (0.02, 0.034, front + 0.0004), M["grille"], parent=g)]
    for side in (-1, 1):  # the speakers either side of the tube
        for i in range(15):
            rest.append(k.box("tv_slot", (0.05, 0.0045, 0.002), (side * (ow / 2 + 0.0425), 0.15 + i * 0.021, front + 0.0006), M["grille"], parent=g))
    for i in range(5):
        rest.append(k.box("tv_key", (0.018, 0.007, 0.003), (0.07 + i * 0.027, 0.06, front + 0.001), M["silver_dark"], parent=g))
    for i, mat in enumerate(("jack_yellow", "case_white", "jack_red")):  # the front AV sockets
        rest.append(k.cylinder("tv_jack", 0.0055, 0.004, (-0.29 + i * 0.024, 0.06, front + 0.001), M[mat], axis="z", segs=16, parent=g))
    tagged(rest, "furn", 1.6)
    screen = k.picture("screen", (sw, sh), (sx, sy, sz), M["screen"], parent=g)
    led = k.box("tv_led", (0.008, 0.004, 0.002), (0.25, 0.06, front + 0.0008), M["led"], parent=g)
    # The click target, solid where the set is: the bezel's block, the tapered shell, the plinth.
    hit = room_art.hit_material()
    hull = room_art.hull("hit_tv", [k.box("hit_tv", (W, H - 0.015, 0.07), (0, cy, front - 0.035), hit, bevel=0.005, parent=g),
                                    k.box("hit_tv_shell", (0.66, 0.5, 0.37), (0, 0.275, -0.015), hit, bevel=0.012, taper=(0.7, 0.78), parent=g),
                                    k.box("hit_tv_plinth", (0.6, 0.015, 0.34), (0, 0.0075, 0.03), hit, parent=g)])
    return screen, led, hull


def lamp_and_table(M):
    at = tuple(LAYOUT["lamp"]["at"])
    g = k.group("side", at)
    tagged([k.cylinder("table_top", 0.26, 0.025, (0, 0.5625, 0), M["walnut"], segs=48, parent=g),
            k.cylinder("table_stem", 0.02, 0.53, (0, 0.285, 0), M["chrome"], segs=16, parent=g),
            k.cylinder("table_foot", 0.17, 0.02, (0, 0.01, 0), M["chrome"], segs=40, parent=g),
            k.lathe("lamp_foot", [(0.0, 0), (0.075, 0), (0.085, 0.02), (0.06, 0.09), (0.04, 0.2), (0.05, 0.27), (0.018, 0.3), (0.012, 0.36)], (0, 0.575, 0), M["ceramic"], parent=g),
            k.cylinder("lamp_shade", 0.19, 0.24, (0, 0.575 + 0.46, 0), M["shade"], segs=48, radius2=0.13, caps=False, parent=g)], "furn", 0.9)
    for i, (mat, turn) in enumerate((("case_blue", 0.5), ("curtain", 0.38), ("paper", 0.62))):
        tag(k.box("book", (0.125 - i * 0.008, 0.024, 0.175 - i * 0.01), (-0.105, 0.587 + i * 0.024, 0.07), M[mat], turn=turn, bevel=0.002, parent=g), "furn", 0.9)
    bulb = bpy.data.lights.new("lamp", "POINT")
    bulb.color, bulb.energy = LIGHT["lamp"]
    bulb.shadow_soft_size = 0.05
    o = k.link(bpy.data.objects.new("lamp", bulb))
    o.location = k.V(at[0], LAYOUT["lamp"]["bulb"], at[2])
    return [o]


def armchair(M):
    """The armchair in the corner right of the bench, its back to the lamp's
    table and turned to face across the room toward the rug, with a little
    side table at its left shoulder, between the bench and the lamp, and a
    box of tissues on that. Both stand where the title view's right edge
    still takes them in."""
    g = k.group("chair", (1.72, 0, 1.12), -0.85)
    parts = [k.box("chair_seat", (0.62, 0.2, 0.62), (0, 0.33, 0.02), M["cloth"], bevel=0.05, segs=3, parent=g),
             k.box("chair_base", (0.78, 0.2, 0.74), (0, 0.19, -0.02), M["cloth"], bevel=0.03, parent=g),
             k.box("chair_back", (0.78, 0.62, 0.2), (0, 0.55, -0.32), M["cloth"], bevel=0.07, segs=3, parent=g)]
    for s in (-1, 1):
        parts.append(k.box("chair_arm", (0.16, 0.36, 0.74), (s * 0.39, 0.42, -0.02), M["cloth"], bevel=0.06, segs=3, parent=g))
        for z in (-0.3, 0.28):
            parts.append(k.cylinder("chair_leg", 0.025, 0.1, (s * 0.33, 0.05, z), M["walnut_dark"], segs=12, radius2=0.018, parent=g))
    tagged(parts, "furn", 0.5)
    # The side table: a round walnut top on a turned stem and a disc foot.
    t = k.group("tissue_table", (1.53, 0, 0.35), 0.4)
    top = 0.5
    tagged([k.cylinder("tissue_table_top", 0.15, 0.022, (0, top - 0.011, 0), M["walnut"], segs=32, parent=t),
            k.lathe("tissue_table_stem", [(0.0, 0.03), (0.03, 0.03), (0.022, 0.1), (0.016, 0.3), (0.026, 0.42), (0.02, top - 0.022), (0.0, top - 0.022)], (0, 0, 0), M["walnut_dark"], segs=16, parent=t),
            k.cylinder("tissue_table_foot", 0.11, 0.03, (0, 0.015, 0), M["walnut_dark"], segs=32, radius2=0.1, parent=t)], "furn", 1.0)
    # The tissues: a box with an oval slot, one sheet standing out of it.
    b = k.group("tissues", (0.01, top, 0.02), -0.5, parent=t)
    BW, BH, BD = 0.23, 0.085, 0.12
    tagged([k.box("tissue_box", (BW, BH, BD), (0, BH / 2, 0), M["tissue_box"], bevel=0.004, parent=b),
            k.sphere("tissue_slot", 0.05, (0, BH, 0), M["paper"], scale=(1.0, 0.04, 0.32), segs=16, parent=b)], "furn", 1.2)
    # The sheet: two creased peaks, pinched in the slot and flared above it.
    for x, height, radius, lean, turn in ((-0.012, 0.075, 0.042, 0.18, 0.3), (0.018, 0.055, 0.034, -0.32, -0.5)):
        sheet = k.cylinder("tissue", radius, height, (x, BH + height / 2 - 0.006, 0), M["tissue"], segs=9, radius2=0.008, parent=b)
        sheet.scale = (1.0, 0.45, 1.0)  # flattened front to back (Blender's Y is the page's depth)
        sheet.rotation_euler = (0.1, lean, turn)
        tag(sheet, "furn", 1.2)


def desk_chair(M, pc):
    """A late-nineties office chair at the PC's desk, swung a little out from
    it toward the room: five-star base on casters, a gas lift, a padded
    seat and back in charcoal-blue cloth, and T-shaped arms. Its back stays
    below the monitor's glass in the room's views and out of the camera's way
    when it goes in close to the PC (room.ts, `closeUp`)."""
    g = k.group("desk_chair", (-0.28, 0, 0.68), math.pi - 0.5, parent=pc)
    parts = []
    for i in range(5):  # the star and its casters
        a = i * 2 * math.pi / 5 + 0.3
        parts.append(k.box("chair_star", (0.04, 0.03, 0.27), (math.sin(a) * 0.15, 0.075, math.cos(a) * 0.15), M["plastic_dark"], turn=a, bevel=0.008, parent=g))
        tip = (math.sin(a) * 0.28, 0, math.cos(a) * 0.28)
        parts.append(k.box("chair_fork", (0.03, 0.035, 0.04), (tip[0], 0.058, tip[2]), M["plastic_dark"], turn=a, bevel=0.006, parent=g))
        parts.append(k.cylinder("chair_caster", 0.022, 0.026, (tip[0], 0.022, tip[2]), M["grille"], axis="x", segs=12, turn=a, parent=g))
    parts += [k.cylinder("chair_hub", 0.04, 0.05, (0, 0.08, 0), M["plastic_dark"], segs=20, parent=g),
              k.cylinder("chair_shroud", 0.03, 0.17, (0, 0.18, 0), M["plastic_dark"], segs=16, radius2=0.026, parent=g),
              k.cylinder("chair_lift", 0.018, 0.14, (0, 0.33, 0), M["chrome"], segs=16, parent=g),
              k.box("chair_mech", (0.2, 0.04, 0.22), (0, 0.405, 0.0), M["plastic_dark"], bevel=0.006, parent=g),
              k.box("chair_pan", (0.46, 0.02, 0.44), (0, 0.435, 0.01), M["plastic_dark"], bevel=0.008, parent=g),
              k.box("chair_cushion", (0.46, 0.065, 0.44), (0, 0.474, 0.015), M["cloth_office"], bevel=0.028, segs=3, parent=g)]
    # The back on its spine: a bar up from behind the seat, the pad leaning back a touch.
    spine = k.box("chair_spine", (0.06, 0.03, 0.2), (0, 0.42, -0.18), M["plastic_dark"], bevel=0.006, parent=g)
    rise = k.box("chair_rise", (0.06, 0.26, 0.025), (0, 0.55, -0.27), M["plastic_dark"], bevel=0.006, parent=g)
    rise.rotation_euler = (-0.1, 0, 0)
    back = k.box("chair_back", (0.42, 0.3, 0.07), (0, 0.71, -0.255), M["cloth_office"], bevel=0.03, segs=3, parent=g)
    back.rotation_euler = (-0.12, 0, 0)
    parts += [spine, rise, back]
    for s in (-1, 1):  # the arms
        parts += [k.box("chair_arm_post", (0.025, 0.2, 0.05), (s * 0.255, 0.53, -0.02), M["plastic_dark"], bevel=0.005, parent=g),
                  k.box("chair_arm_bar", (0.025, 0.02, 0.14), (s * 0.255, 0.44, -0.02), M["plastic_dark"], parent=g),
                  k.box("chair_arm_pad", (0.06, 0.03, 0.24), (s * 0.255, 0.645, 0.0), M["plastic_dark"], bevel=0.01, parent=g)]
    tagged(parts, "furn", 0.8)


def plant(M):
    at = (-2.12, 0, 0.4)
    g = k.group("plant", at)
    parts = [k.lathe("pot", [(0.0, 0), (0.15, 0), (0.2, 0.3), (0.215, 0.3), (0.215, 0.34), (0.19, 0.34), (0.18, 0.31), (0.0, 0.31)], (0, 0, 0), M["pot"], parent=g),
             k.cylinder("soil", 0.185, 0.01, (0, 0.305, 0), M["soil"], segs=32, parent=g)]
    rnd = np.random.default_rng(7)
    for i in range(13):
        a = i * 2.39996 + rnd.uniform(-0.2, 0.2)
        reach, height = rnd.uniform(0.16, 0.36), rnd.uniform(0.5, 1.0)
        tip = (math.sin(a) * reach, 0.31 + height, math.cos(a) * reach)
        mid = (tip[0] * 0.35, 0.31 + height * 0.6, tip[2] * 0.35)
        parts.append(k.tube("stem", [(0, 0.31, 0), mid, tip], 0.006, M["leaf"], parent=g, sides=6))
        leaf = k.sphere("leaf", 0.1, (tip[0], tip[1] - 0.01, tip[2]), M["leaf"], scale=(0.75, 0.035, 1.45), parent=g, segs=12, turn=a)
        leaf.rotation_euler = (rnd.uniform(-0.9, -0.3), 0, a)
        parts.append(leaf)
    tagged(parts, "furn", 0.9)


def computer(M):
    """A late-nineties beige PC on a desk between the plant and the bench: the
    tower, a 15-inch monitor gone to sleep, a keyboard, a mouse, a mug and
    the office chair (`desk_chair`).
    The page's sound gives it its fans and its disk (web/src/halo2/crtAudio.ts).
    Returns the monitor's glass (`pc_screen`, which the page draws on; its
    middle, size and facing are `pc` in roomLayout.json) and the click target."""
    g = k.group("pc", (-1.4, 0, 0.36), 0.1)
    DW, DD, DH = 0.92, 0.6, 0.7
    parts = [k.box("desk_top", (DW, 0.028, DD), (0, DH - 0.014, 0), M["walnut"], bevel=0.003, parent=g),
             k.box("desk_rail", (DW - 0.08, 0.05, 0.016), (0, DH - 0.053, -DD / 2 + 0.05), M["frame_black"], parent=g)]
    tag(parts[0], "furn", 1.6)
    for x in (-DW / 2 + 0.035, DW / 2 - 0.035):
        for z in (-DD / 2 + 0.04, DD / 2 - 0.04):
            parts.append(k.cylinder("desk_leg", 0.014, DH - 0.028, (x, (DH - 0.028) / 2, z), M["frame_black"], segs=12, parent=g))
    # The tower, on the desk's left.
    t = k.group("tower", (-0.31, DH, -0.04), 0.0, parent=g)
    TW, TH, TD = 0.19, 0.42, 0.42
    fz = TD / 2
    tower = k.box("tower", (TW, TH, TD), (0, TH / 2, 0), M["beige"], bevel=0.006, parent=t)
    tag(tower, "furn", 1.5)
    parts += [k.box("tower_bay", (0.15, 0.042, 0.003), (0, TH - 0.05 - i * 0.048, fz + 0.001), M["beige_dark" if i else "beige"], bevel=0.001, parent=t) for i in range(3)]
    parts += [k.box("tower_tray", (0.13, 0.004, 0.002), (0, TH - 0.058, fz + 0.003), M["beige_dark"], parent=t),
              k.box("tower_floppy", (0.1, 0.026, 0.003), (0.018, TH - 0.205, fz + 0.001), M["beige_dark"], parent=t),
              k.box("tower_slot", (0.088, 0.004, 0.002), (0.018, TH - 0.203, fz + 0.003), M["grille"], parent=t),
              k.cylinder("tower_power", 0.011, 0.004, (-0.055, TH - 0.262, fz + 0.001), M["beige_dark"], axis="z", segs=20, parent=t),
              k.box("tower_reset", (0.012, 0.008, 0.003), (-0.02, TH - 0.262, fz + 0.001), M["beige_dark"], parent=t),
              k.box("tower_led_power", (0.007, 0.004, 0.002), (0.03, TH - 0.262, fz + 0.001), M["led_green"], parent=t),
              k.box("tower_led_disk", (0.007, 0.004, 0.002), (0.05, TH - 0.262, fz + 0.001), M["led_amber"], parent=t)]
    parts += [k.box("tower_vent", (0.13, 0.005, 0.002), (0, 0.035 + i * 0.013, fz + 0.0006), M["grille"], parent=t) for i in range(7)]
    # The monitor, turned a little to whoever sits at it.
    m = k.group("monitor", (0.15, DH, -0.06), 0.22, parent=g)
    MW, MH, front = 0.37, 0.33, 0.17
    sw, sh = 0.275, 0.207
    parts += [k.frame("monitor_bezel", (MW, MH), (sw, sh), 0.06, (0, 0.06 + MH / 2, front), M["beige"], bevel=0.004, drop=0.012, parent=m),
              k.box("monitor_shell", (MW - 0.03, MH - 0.02, 0.3), (0, 0.06 + MH / 2, 0.0), M["beige"], bevel=0.01, taper=(0.62, 0.7), parent=m),
              k.box("monitor_tube", (sw + 0.004, sh + 0.004, 0.004), (0, 0.072 + MH / 2, front - 0.02), M["glass_dark"], parent=m),
              k.cylinder("monitor_neck", 0.06, 0.05, (0, 0.04, 0.02), M["beige_dark"], segs=24, radius2=0.085, parent=m),
              k.cylinder("monitor_foot", 0.125, 0.018, (0, 0.009, 0.02), M["beige"], segs=32, parent=m),
              k.cylinder("monitor_power", 0.008, 0.004, (0.14, 0.085, front + 0.001), M["beige_dark"], axis="z", segs=16, parent=m),
              k.box("monitor_led", (0.006, 0.004, 0.002), (0.115, 0.085, front + 0.001), M["led_amber"], parent=m)]
    # The glass the page draws on: the bezel's whole opening, just proud of the tube.
    glass = k.picture("pc_screen", (sw, sh), (0, 0.072 + MH / 2, front - 0.0175), M["pc_screen"], parent=m)
    # What is on the desk in front of them.
    parts += [k.box("keyboard", (0.44, 0.022, 0.155), (0.12, DH + 0.011, 0.19), M["beige"], turn=0.12, bevel=0.004, parent=g),
              k.box("keyboard_keys", (0.41, 0.006, 0.12), (0.12, DH + 0.025, 0.188), M["beige_dark"], turn=0.12, parent=g),
              k.sphere("mouse", 0.03, (0.4, DH + 0.012, 0.2), M["beige"], scale=(1.0, 0.55, 1.6), parent=g, segs=12),
              k.tube("mouse_lead", [(0.4, DH + 0.012, 0.16), (0.41, DH + 0.006, 0.05), (0.36, DH + 0.006, -0.1), (0.3, DH + 0.006, -0.24)], 0.002, M["beige_dark"], parent=g, sides=6),
              k.cylinder("mug", 0.038, 0.09, (-0.36, DH + 0.045, 0.22), M["ceramic"], segs=24, parent=g)]
    tagged(parts[1:], "furn", 1.0)
    # The click target: the tower, the monitor (its bezel's block, tapered shell, neck and foot)
    # and the keyboard, each solid where it stands.
    hit = room_art.hit_material()
    hull = room_art.hull("hit_pc", [
        k.box("hit_pc", (TW, TH, TD), (0, TH / 2, 0), hit, bevel=0.006, parent=t),
        k.box("hit_pc_bezel", (MW, MH, 0.06), (0, 0.06 + MH / 2, front - 0.03), hit, bevel=0.004, parent=m),
        k.box("hit_pc_shell", (MW - 0.03, MH - 0.02, 0.3), (0, 0.06 + MH / 2, 0.0), hit, bevel=0.01, taper=(0.62, 0.7), parent=m),
        k.cylinder("hit_pc_neck", 0.06, 0.05, (0, 0.04, 0.02), hit, segs=24, radius2=0.085, parent=m),
        k.cylinder("hit_pc_foot", 0.125, 0.018, (0, 0.009, 0.02), hit, segs=32, parent=m),
        k.box("hit_pc_keyboard", (0.44, 0.022, 0.155), (0.12, DH + 0.011, 0.19), hit, turn=0.12, bevel=0.004, parent=g),
        k.box("hit_pc_keys", (0.41, 0.006, 0.12), (0.12, DH + 0.025, 0.188), hit, turn=0.12, parent=g)])
    desk_chair(M, g)
    check_pc(glass, (sw, sh), 0.1 + 0.22)
    return glass, hull


def check_pc(glass, size, turn):
    """roomLayout.json's `pc` must say where the glass is: the page aims a
    camera into it. Stop, with the right numbers, if it does not."""
    bpy.context.view_layer.update()
    c = glass.matrix_world.translation
    centre = [round(c.x, 4), round(c.z, 4), round(-c.y, 4)]
    want = {"centre": centre, "size": [round(v, 4) for v in size], "turn": round(turn, 4)}
    have = LAYOUT.get("pc", {})
    close = lambda a, b: abs(a - b) < 5e-4
    if not (have and all(close(a, b) for a, b in zip(have["centre"], want["centre"])) and all(close(a, b) for a, b in zip(have["size"], want["size"]))
            and close(have["turn"], want["turn"])):
        raise SystemExit(f"roomLayout.json: pc should be {json.dumps(want)}")


def cushions(M):
    """Two floor cushions on the rug, where someone sat to play."""
    for name, size, at, turn, tilt, mat in (("cushion", (0.52, 0.15, 0.52), (-0.55, 0.088, 2.25), 0.5, 0.0, "cushion_red"),
                                            ("cushion", (0.46, 0.13, 0.46), (-0.2, 0.2, 2.62), -0.3, 0.5, "cushion_ochre")):
        c = k.box(name, size, at, M[mat], turn=turn, bevel=0.06, segs=3)
        c.rotation_euler = (tilt, 0, turn)
        tag(c, "furn", 0.6)


def shelf(M):
    g = k.group("shelf", (1.05, 1.32, 0.11))
    parts = [k.box("shelf_board", (1.1, 0.03, 0.22), (0, 0, 0), M["walnut"], bevel=0.003, parent=g)]
    for x in (-0.4, 0.4):
        parts.append(k.box("shelf_arm", (0.02, 0.12, 0.16), (x, -0.075, -0.02), M["chrome"], parent=g))
    mats = ("case_green", "case_green", "case_dark", "case_green", "case_blue", "case_green", "case_green", "case_white", "case_green", "case_dark", "case_green")
    for i, name in enumerate(mats):
        c = k.box("shelf_case", (0.0146, 0.19, 0.135), (-0.47 + i * 0.0152, 0.111, -0.01), M[name], parent=g)
        parts.append(c)
    lean = k.box("shelf_case", (0.0146, 0.19, 0.135), (-0.285, 0.108, -0.01), M["case_green"], parent=g)
    lean.rotation_euler = (0, 0.2, 0)
    parts.append(lean)
    parts += [k.box("speaker", (0.13, 0.21, 0.15), (0.38, 0.12, -0.01), M["silver"], bevel=0.006, parent=g),
              k.cylinder("speaker_cone", 0.042, 0.004, (0.38, 0.1, 0.066), M["grille"], axis="z", segs=32, parent=g),
              k.cylinder("speaker_tweeter", 0.016, 0.004, (0.38, 0.175, 0.066), M["grille"], axis="z", segs=24, parent=g)]
    tagged(parts, "furn", 1.0)


def cases(M):
    """Three games lying by the console, and Halo 2 leaning on the wall, its
    lid swung open on the spine and the DVD's tray inside."""
    for i in range(3):
        c = k.box("case_stack", (0.135, 0.015, 0.19), (1.14 + (i % 2) * 0.012, BENCH_TOP + 0.0075 + i * 0.0152, 0.24 - (i % 3) * 0.01), M["case_green"], bevel=0.002)
        c.rotation_euler = (0, 0, 1.9 + (i - 1) * 0.09)
        tag(c, "furn", 2.0)
    at, lean = LAYOUT["case"]["at"], LAYOUT["case"]["lean"]
    g = k.group("halo2", at)
    g.rotation_euler = (-lean, 0, 0)
    body = k.box("case_body", (0.135, 0.19, 0.015), (0, 0.095, 0), M["case_green"], bevel=0.002, parent=g)
    tray = k.box("case_tray", (0.121, 0.176, 0.004), (0, 0.095, 0.006), M["case_white"], bevel=0.002, parent=g)
    # The lid, hinged on the spine (the case's left edge, upright) and swung
    # open 165 degrees, a little toward the viewer. A turn about the page's
    # +Y (the spine) is k.group's `turn`. Open, the lid shows its inside, so
    # the cover's picture is there, turned to face it: its left edge at the
    # lid's free edge, its top up.
    hinge = k.group("case_hinge", (-0.0675, 0.095, 0.0077), -math.radians(165), parent=g)
    lid = k.box("case_lid", (0.131, 0.186, 0.003), (0.0655, 0, 0), M["case_green"], bevel=0.002, parent=hinge)
    cover = k.picture("case_cover", (0.129, 0.183), (0.0655, 0, -0.0018), M["cover"], turn=math.pi, parent=hinge)
    tag(body, "case", 0.45)
    tag(tray, "case", 0.8)
    tag(lid, "case", 0.8)
    tag(cover, "case", 1.0)


def lead(M):
    """A controller's lead from port one, off toward whoever is playing. It
    clears the bench: over the front edge, down in front of the doors, and
    away along the floor."""
    x, y, z = LAYOUT["xbox"]["at"]
    a = LAYOUT["xbox"]["turn"]
    port = lambda lx, lz: (x + lx * math.cos(a) + lz * math.sin(a), y + 0.026, z - lx * math.sin(a) + lz * math.cos(a))
    p0, p1 = port(-0.118, 0.134), port(-0.118, 0.2)
    pts = [p0, p1, (p1[0] + 0.03, BENCH_TOP + 0.025, 0.70), (p1[0] + 0.05, 0.25, 0.72),
           (p1[0] + 0.05, 0.03, 0.70), (0.75, 0.02, 1.2), (0.5, 0.02, 1.6), (0.8, 0.02, 2.3), (0.7, 0.02, 3.8)]
    tag(k.tube("lead", pts, 0.0032, M["lead"]), "furn", 1.0)


def lights():
    """The dusk through the window, and a shaded lamp behind the viewer."""
    out = []
    sky = bpy.data.lights.new("window", "AREA")
    sky.shape = "RECTANGLE"
    sky.size, sky.size_y = 1.1, 1.0
    sky.color, sky.energy = LIGHT["window"]
    o = k.link(bpy.data.objects.new("window", sky))
    o.location = k.V(-RW / 2 - 0.05, 1.5, 1.35)
    o.rotation_euler = (0, -math.pi / 2, 0)  # an area light shines along its -Z: turn that to the room's +X
    out.append(o)
    fill = bpy.data.lights.new("fill", "AREA")
    fill.size = 0.8
    fill.color, fill.energy = LIGHT["fill"]
    f = k.link(bpy.data.objects.new("fill", fill))
    f.location = k.V(1.9, 2.0, 3.2)
    aim = k.V(0.5, 0.7, 0.3) - f.location
    f.rotation_euler = aim.to_track_quat("-Z", "Y").to_euler()
    out.append(f)
    return out


def console(path):
    """The console's meshes, in place, as shadow casters and for the stills."""
    before = set(bpy.data.objects)
    bpy.ops.import_scene.gltf(filepath=path)
    new = [o for o in bpy.data.objects if o not in before]
    root = k.group("xbox", LAYOUT["xbox"]["at"], LAYOUT["xbox"]["turn"])
    for o in new:
        if o.parent is None:
            o.parent = root
    return root, {o.name.split(".")[0]: o for o in new}


def build(a):
    k.reset()
    k.link(bpy.data.objects.new("tex_origin", None))
    M = materials()
    shell(M)
    bench(M)
    screen, led, hit_tv = television(M)
    lamps = lamp_and_table(M)
    armchair(M)
    plant(M)
    pc_screen, hit_pc = computer(M)
    cushions(M)
    shelf(M)
    cases(M)
    lead(M)
    for piece, weight in room_art.hang(LAYOUT["art"]):
        tag(piece, "art", weight)
    hits = room_art.targets(LAYOUT, [hit_tv, hit_pc])
    lamps += lights()
    root, parts = console(a.xbox)
    world = bpy.data.worlds.new("dark")
    world.use_nodes = True
    world.node_tree.nodes["Background"].inputs["Color"].default_value = (0, 0, 0, 1)
    bpy.context.scene.world = world
    cycles(a.samples)
    return dict(M=M, screen=screen, led=led, pc_screen=pc_screen, lamps=lamps, xbox=root, parts=parts, hits=hits)


def cycles(samples):
    s = bpy.context.scene
    s.render.engine = "CYCLES"
    prefs = bpy.context.preferences.addons["cycles"].preferences
    try:
        prefs.compute_device_type = "METAL"
        prefs.get_devices()
        for d in prefs.devices:
            d.use = True
        s.cycles.device = "GPU"
    except Exception:
        s.cycles.device = "CPU"
    s.cycles.samples = samples
    s.cycles.use_adaptive_sampling = True
    s.cycles.adaptive_threshold = 0.01
    s.cycles.max_bounces = 8
    s.cycles.diffuse_bounces = 5
    s.cycles.sample_clamp_indirect = 6.0
    s.cycles.use_denoising = True
    s.view_settings.view_transform = "AgX"
    s.view_settings.look = LIGHT["look"]
    s.view_settings.exposure = LAYOUT["exposure"]


def lit(S, room=True, tv=0.0):
    """Switch the room's own lights and the TV's picture."""
    for o in S["lamps"]:
        o.hide_render = not room
    for m, strength in EMITTERS:
        m.node_tree.nodes["Principled BSDF"].inputs["Emission Strength"].default_value = strength if room else 0.0
    S["M"]["screen"].node_tree.nodes["Principled BSDF"].inputs["Emission Strength"].default_value = tv
    for name in ("ring", "jewel"):
        for slot in S["parts"][name].material_slots:
            slot.material.node_tree.nodes["Principled BSDF"].inputs["Emission Strength"].default_value = 1.0 if room else 0.0


# ---- baking ------------------------------------------------------------

def atlas(grp, objs):
    """Join a group's meshes and give the result one unique UV layout, each
    source mesh's share of it scaled by its weight."""
    bpy.context.view_layer.update()
    for o in objs:
        me = o.data
        w = me.attributes.new("w", "FLOAT", "FACE")
        w.data.foreach_set("value", np.full(len(me.polygons), o["w"], np.float32))
        world = o.matrix_world.copy()
        o.parent = None
        o.matrix_world = world
    joined = k.join(objs, "bake_" + grp)
    me = joined.data
    layer = me.uv_layers.new(name="bake")
    me.uv_layers.active = layer
    layer.active_render = True
    bpy.ops.object.mode_set(mode="EDIT")
    bpy.ops.mesh.select_all(action="SELECT")
    bpy.ops.uv.smart_project(angle_limit=math.radians(66), island_margin=0.0, scale_to_bounds=False)
    bpy.ops.uv.average_islands_scale()
    bpy.ops.object.mode_set(mode="OBJECT")
    weights = np.empty(len(me.polygons), np.float32)
    me.attributes["w"].data.foreach_get("value", weights)
    uv = np.empty(len(me.loops) * 2, np.float32)
    me.uv_layers["bake"].data.foreach_get("uv", uv)
    counts = np.empty(len(me.polygons), np.int32)
    me.polygons.foreach_get("loop_total", counts)
    uv = uv.reshape(-1, 2) * np.repeat(weights, counts)[:, None]
    me.uv_layers["bake"].data.foreach_set("uv", uv.ravel())
    bpy.ops.object.mode_set(mode="EDIT")
    bpy.ops.mesh.select_all(action="SELECT")
    bm = bmesh.from_edit_mesh(me)  # the packer takes the UVs that are selected
    uvl = bm.loops.layers.uv["bake"]
    for face in bm.faces:
        for loop in face.loops:
            loop[uvl].select = True
            loop[uvl].select_edge = True
    bmesh.update_edit_mesh(me)
    bpy.ops.uv.pack_islands(rotate=True, margin=0.003, scale=True, shape_method="CONCAVE")
    bpy.ops.object.mode_set(mode="OBJECT")
    uv = np.empty(len(me.loops) * 2, np.float32)
    me.uv_layers["bake"].data.foreach_get("uv", uv)
    print(f"atlas {grp}: uv {uv.min():.3f} to {uv.max():.3f}", flush=True)
    me.attributes.remove(me.attributes["w"])
    return joined


def bake_into(obj, name, size, samples):
    img = bpy.data.images.new(name, size, size, alpha=False, float_buffer=True)
    img.colorspace_settings.name = "Linear Rec.709"
    for slot in obj.material_slots:
        nt = slot.material.node_tree
        node = nt.nodes.get("bake") or nt.nodes.new("ShaderNodeTexImage")
        node.name = "bake"
        node.image = img
        for n in nt.nodes:
            n.select = False
        node.select = True
        nt.nodes.active = node
    s = bpy.context.scene
    s.cycles.samples = samples
    b = s.render.bake
    b.use_pass_direct = b.use_pass_indirect = True
    b.use_pass_diffuse = b.use_pass_emit = True
    b.use_pass_glossy = b.use_pass_transmission = False
    b.margin = max(4, size // 256)
    b.margin_type = "EXTEND"
    b.use_clear = True
    bpy.ops.object.select_all(action="DESELECT")
    obj.select_set(True)
    bpy.context.view_layer.objects.active = obj
    bpy.ops.object.bake(type="COMBINED")
    px = np.empty(size * size * 4, np.float32)
    img.pixels.foreach_get(px)
    bpy.data.images.remove(img)
    return px.reshape(size, size, 4)[..., :3]


def srgb(a):
    a = np.clip(a, 0, 1)
    return np.where(a <= 0.0031308, a * 12.92, 1.055 * np.power(a, 1 / 2.4) - 0.055)


def save_png(path, rgb):
    """Write a (h, w, 3) array of display values, bottom row first, as an 8-bit PNG."""
    h, w, _ = rgb.shape
    img = bpy.data.images.new("out", w, h, alpha=False)
    px = np.ones((h, w, 4), np.float32)
    px[..., :3] = rgb
    img.pixels.foreach_set(px.ravel())
    img.filepath_raw = path
    img.file_format = "PNG"
    img.save()
    bpy.data.images.remove(img)


def bake(S, a):
    groups = {grp: [o for o in BAKED if o["bake"] == grp] for grp in ATLAS}
    joined = {grp: atlas(grp, objs) for grp, objs in groups.items()}
    rng, tvs = LAYOUT["lightmap"]["range"], LAYOUT["lightmap"]["tvScale"]
    for grp, obj in joined.items():
        lit(S, room=True, tv=0.0)
        light = bake_into(obj, grp + "-a", ATLAS[grp] // a.shrink, a.samples)
        print(f"bake {grp} a: max {light.max():.3f} mean {light.mean():.4f}", flush=True)
        save_png(os.path.join(a.out, grp + "-a.png"), srgb(light / rng))
        lit(S, room=False, tv=1.0)
        glow_ = bake_into(obj, grp + "-b", TV_ATLAS[grp] // a.shrink, max(64, a.samples // 2))
        print(f"bake {grp} b: max {glow_.max():.3f} mean {glow_.mean():.4f}", flush=True)
        save_png(os.path.join(a.out, grp + "-b.png"), srgb(glow_ * tvs))
    lit(S, room=True, tv=0.0)
    panorama(S, a)
    save_cover(os.path.join(a.out, "cover.webp"))
    export(S, joined, a)


def panorama(S, a):
    """The room around the console, for its reflections: 512 x 256, the
    page's +X at the middle of the image."""
    s = bpy.context.scene
    cam = bpy.data.cameras.new("pano")
    cam.type = "PANO"
    if hasattr(cam, "panorama_type"):
        cam.panorama_type = "EQUIRECTANGULAR"
    else:
        cam.cycles.panorama_type = "EQUIRECTANGULAR"
    o = k.link(bpy.data.objects.new("pano", cam))
    x, y, z = LAYOUT["xbox"]["at"]
    o.location = k.V(x, y + 0.13, z)
    cam.clip_start = 0.01
    o.rotation_euler = (math.pi / 2, 0, -math.pi / 2)
    for p in k.children(S["xbox"]):
        p.hide_render = True
    s.camera = o
    s.render.resolution_x, s.render.resolution_y, s.render.resolution_percentage = 512, 256, 100
    s.cycles.samples = 96
    s.view_settings.view_transform = "Standard"
    s.view_settings.look = "None"
    s.view_settings.exposure = -math.log2(LAYOUT["lightmap"]["range"])
    s.render.image_settings.file_format = "WEBP"
    s.render.image_settings.quality = 90
    s.render.filepath = os.path.join(a.out, "env.webp")
    bpy.ops.render.render(write_still=True)
    s.view_settings.view_transform = "AgX"
    s.view_settings.look = LIGHT["look"]
    s.view_settings.exposure = LAYOUT["exposure"]
    for p in k.children(S["xbox"]):
        p.hide_render = False


def export(S, joined, a):
    """The baked meshes under materials named <group>.<finish>, plus the
    tube's face, the TV's lamp and the PC monitor's glass, as glTF for
    room-pack.mjs."""
    plain = {}
    for grp, obj in joined.items():
        me = obj.data
        while len(me.uv_layers) > 1:
            me.uv_layers.remove(next(l for l in me.uv_layers if l.name != "bake"))
        for slot in obj.material_slots:
            name = f"{grp}.{slot.material.get('finish', 'matte')}"
            plain.setdefault(name, bpy.data.materials.new(name))
            slot.material = plain[name]
        obj.name = grp
    screen, led, pc_screen = S["screen"], S["led"], S["pc_screen"]
    for o in (screen, pc_screen):
        o.data.uv_layers[0].name = "uv"
    for o, name in ((screen, "screen"), (led, "tv_led"), (pc_screen, "pc_screen")):
        old = bpy.data.materials.get(name)
        if old:  # the modelling material steps aside, so the exported one keeps the name exactly
            old.name = name + ".model"
        world = o.matrix_world.copy()
        o.parent = None
        o.matrix_world = world
        o.name = name
        o.data.materials.clear()
        o.data.materials.append(bpy.data.materials.new(name))
    bpy.ops.object.select_all(action="DESELECT")
    for o in [*joined.values(), screen, led, pc_screen, *S["hits"]]:
        o.select_set(True)
    bpy.ops.export_scene.gltf(filepath=os.path.join(a.out, "room.gltf"), export_format="GLTF_SEPARATE", use_selection=True,
                              export_yup=True, export_apply=True, export_cameras=False, export_lights=False,
                              export_animations=False, export_materials="EXPORT")


# ---- frames ------------------------------------------------------------

def camera(view, aspect, focus):
    s = bpy.context.scene
    cam = bpy.data.cameras.new("view")
    cam.sensor_fit = "VERTICAL"
    cam.angle_y = math.radians(view["fov"])
    cam.clip_start = 0.05
    o = k.link(bpy.data.objects.new("view", cam))
    o.location = k.V(*view["pos"])
    o.rotation_euler = (k.V(*view["at"]) - o.location).to_track_quat("-Z", "Y").to_euler()
    cam.dof.use_dof = True
    cam.dof.aperture_fstop = LIGHT["fstop"]
    cam.dof.focus_distance = (k.V(*focus) - o.location).length
    s.camera = o
    return o


def pose(S, state, picture):
    """The ring amber with no disc and green with one; the tray rests shut in both."""
    lit(S, room=True, tv=LAYOUT["screen"]["gain"])
    opened = state == "nodisc"
    p = S["parts"]["ring"].material_slots[0].material.node_tree.nodes["Principled BSDF"]
    p.inputs["Emission Color"].default_value = (1.0, 0.42, 0.03, 1) if opened else (0.5, 0.88, 0.0, 1)
    nt = S["M"]["screen"].node_tree
    tx = nt.nodes.get("picture") or nt.nodes.new("ShaderNodeTexImage")
    tx.name = "picture"
    if picture and os.path.exists(picture):
        tx.image = bpy.data.images.load(picture)
        nt.links.new(tx.outputs["Color"], nt.nodes["Principled BSDF"].inputs["Emission Color"])


def render(path, size, fmt="WEBP"):
    s = bpy.context.scene
    s.render.resolution_x, s.render.resolution_y = size
    s.render.resolution_percentage = 100
    s.render.image_settings.file_format = fmt
    s.render.image_settings.quality = 82
    s.render.filepath = path
    bpy.ops.render.render(write_still=True)


def tube_at():
    """The middle of the picture, in the room."""
    tv, c = LAYOUT["tv"], LAYOUT["screen"]["centre"]
    ca, sa = math.cos(tv["turn"]), math.sin(tv["turn"])
    return (tv["at"][0] + c[0] * ca + c[2] * sa, tv["at"][1] + c[1], tv["at"][2] - c[0] * sa + c[2] * ca)


def stills(S, a):
    for state, picture in (("nodisc", a.screen_nodisc), ("disc", a.screen_disc)):
        pose(S, state, picture)
        for shape, views, size in (("wide", LAYOUT["views"], (1600, 900)), ("tall", LAYOUT["portrait"], (900, 1600))):
            cam = camera(views["title"], size[0] / size[1], tube_at())
            render(os.path.join(a.out, f"still-{state}-{shape}.webp"), size)
            bpy.data.objects.remove(cam)


def look(S, a):
    pose(S, "disc" if a.screen_disc else "nodisc", a.screen_disc or a.screen_nodisc)
    for name in a.look.split(","):
        views = LAYOUT["portrait"] if name.startswith("tall-") else LAYOUT["views"]
        size = (450, 800) if name.startswith("tall-") else (960, 540)
        cam = camera(views[name.replace("tall-", "")], size[0] / size[1], tube_at())
        render(os.path.join(a.out, f"look-{name}.png"), size, "PNG")
        bpy.data.objects.remove(cam)


if __name__ == "__main__":
    ap = argparse.ArgumentParser()
    ap.add_argument("--out", required=True)
    ap.add_argument("--xbox", required=True)
    ap.add_argument("--cover", default="", help="a picture of your own for the game case, in place of the drawn cover")
    ap.add_argument("--poster", default="", help="a picture of your own for the framed poster left of the TV")
    ap.add_argument("--cover-only", action="store_true", help="write DIR/cover.webp and stop")
    ap.add_argument("--bake", action="store_true")
    ap.add_argument("--stills", action="store_true")
    ap.add_argument("--look", default="")
    ap.add_argument("--screen-nodisc", default="")
    ap.add_argument("--screen-disc", default="")
    ap.add_argument("--samples", type=int, default=256)
    ap.add_argument("--shrink", type=int, default=1, help="divide the atlases' sizes, for a quick trial")
    ap.add_argument("--save", default="", help="also save the scene as a .blend")
    a = k.args(ap)
    os.makedirs(a.out, exist_ok=True)
    COVER = a.cover
    POSTER = a.poster
    if a.cover_only:
        save_cover(os.path.join(a.out, "cover.webp"))
        sys.exit(0)
    S = build(a)
    if a.save:
        bpy.ops.wm.save_as_mainfile(filepath=a.save)
    if a.look:
        look(S, a)
    if a.stills:
        stills(S, a)
    if a.bake:
        bake(S, a)
