"""Turn a downloaded Xbox model into the room's console (docs/apps/h2-web/web-room.md,
"The console"): the one step that replaces xbox_placeholder.py's stand-in.

    blender -b --python web/scripts/halo2/xbox_import.py -- --src DOWNLOAD --out DIR \
        [--turn 0|180] [--flip] [--tris 60000] [--parts web/scripts/halo2/xbox_parts.json] \
        [--title T --author A --licence L --href URL --licence-href URL]

DOWNLOAD is a model file (.glb, .gltf, .fbx, .obj) or a folder holding one.
The script:
  1. joins the model and stands it in the page's frame at the 2001 console's
     size, 324 x 100 x 265 mm, each axis its own, its base on y = 0, its
     front toward +Z. The shortest
     side is taken as the height and the longest as the width. Of the four
     ways that leaves (front or back forward, either side up) it takes the
     one that puts faces in the most part regions; --turn and --flip choose
     instead;
  2. cuts out the parts the page moves and lights, by the regions in
     xbox_parts.json (page frame, metres): tray, eject, ring, power, jewel.
     The tray gets a drawer behind its door, with the seat a disc lies on;
  3. decimates everything to about --tris triangles and caps textures at 1024;
  4. writes DIR/xbox.glb with the nodes body, tray (and disc_seat), eject,
     power, ring and jewel, DIR/xbox-parts.png (the parts in flat colours,
     to check the regions against) and, given --title, the model's credit in
     web/src/halo2/roomCredits.json.
Then bake and pack with it: room.py --xbox DIR/xbox.glb --bake --stills, and
room-pack.mjs --room DIR --xbox DIR/xbox.glb.
"""

import argparse
import json
import math
import os
import sys

import bmesh
import bpy
from mathutils import Matrix, Vector

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import room_kit as k  # noqa: E402

HERE = os.path.dirname(os.path.abspath(__file__))
LAYOUT = json.load(open(os.path.join(HERE, "..", "..", "src", "halo2", "roomLayout.json")))
WIDTH, HEIGHT, DEPTH = LAYOUT["xbox"]["size"]
FRONT = DEPTH / 2
FORMATS = {".glb": "gltf", ".gltf": "gltf", ".fbx": "fbx", ".obj": "obj"}
PARTS = ("jewel", "ring", "eject", "power", "tray")


def find(src):
    if os.path.isfile(src):
        return src
    for folder, _, files in os.walk(src):
        for name in sorted(files, key=lambda n: list(FORMATS).index(os.path.splitext(n)[1].lower()) if os.path.splitext(n)[1].lower() in FORMATS else 99):
            if os.path.splitext(name)[1].lower() in FORMATS:
                return os.path.join(folder, name)
    raise SystemExit(f"no model (.glb, .gltf, .fbx, .obj) under {src}")


def load(path):
    kind = FORMATS[os.path.splitext(path)[1].lower()]
    if kind == "gltf":
        bpy.ops.import_scene.gltf(filepath=path)
    elif kind == "fbx":
        bpy.ops.import_scene.fbx(filepath=path)
    else:
        bpy.ops.wm.obj_import(filepath=path)
    meshes = [o for o in bpy.context.scene.objects if o.type == "MESH"]
    if not meshes:
        raise SystemExit(f"{path} holds no mesh")
    bpy.context.view_layer.update()
    for o in meshes:  # out of any hierarchy, keeping where it stands
        world = o.matrix_world.copy()
        o.parent = None
        o.matrix_world = world
    for o in list(bpy.context.scene.objects):
        if o.type != "MESH":
            bpy.data.objects.remove(o)
    body = k.join(meshes, "body")
    body.data.transform(body.matrix_world)
    body.matrix_world = Matrix.Identity(4)
    return body


def stand(body, turn, flip):
    """Into the page's frame (Blender's: +X right, -Y front, +Z up), sized and centred."""
    me = body.data
    co = [v.co.copy() for v in me.vertices]
    lo = Vector([min(c[i] for c in co) for i in range(3)])
    hi = Vector([max(c[i] for c in co) for i in range(3)])
    size = hi - lo
    order = sorted(range(3), key=lambda i: size[i])  # height, depth, width
    axes = [Vector((1, 0, 0)), Vector((0, 1, 0)), Vector((0, 0, 1))]
    x, z = axes[order[2]], axes[order[0]]
    y = z.cross(x)
    basis = Matrix((x, y, z)).to_4x4()  # rows: the model's width, depth and height axes
    me.transform(basis)
    if flip:
        me.transform(Matrix.Rotation(math.pi, 4, "X"))
    if turn:
        me.transform(Matrix.Rotation(math.radians(turn), 4, "Z"))
    co = [v.co for v in me.vertices]
    lo = Vector([min(c[i] for c in co) for i in range(3)])
    hi = Vector([max(c[i] for c in co) for i in range(3)])
    # Stand it at the console's full size, each axis its own, so the part
    # regions (which assume the canonical front face at z = DEPTH / 2) hold
    # whatever the model's own proportions.
    stretch = Matrix.Diagonal((WIDTH / (hi.x - lo.x), DEPTH / (hi.y - lo.y), HEIGHT / (hi.z - lo.z), 1.0))
    me.transform(stretch @ Matrix.Translation((-(lo.x + hi.x) / 2, -(lo.y + hi.y) / 2, -lo.z)))
    if me.polygons and basis.determinant() < 0:
        me.flip_normals()
    me.update()
    return f"{WIDTH * 1000:.0f} x {DEPTH * 1000:.0f} x {HEIGHT * 1000:.0f} mm (width, depth, height)"


def found(mesh, regions):
    """How many part regions hold at least one face of a stood mesh."""
    centres = [sum((mesh.vertices[i].co for i in p.vertices), Vector()) / len(p.vertices) for p in mesh.polygons]
    return sum(any(inside(regions[name], c) for c in centres) for name in PARTS)


def orient(body, regions, turn, flip):
    """Stand the model, trying each way round unless told which."""
    ways = [(turn, flip)] if turn is not None else [(t, f) for f in (False, True) for t in (0, 180)]
    source, best = body.data, None
    for t, f in ways:
        trial = source.copy()
        body.data = trial
        size = stand(body, t, f)
        score = found(trial, regions)
        if best is None or score > best[0]:
            best = (score, trial, t, f, size)
    body.data = best[1]
    print(f"stood: {best[4]}; turn {best[2]}, flip {best[3]}; {best[0]} of {len(PARTS)} part regions hold faces", flush=True)


def inside(region, p):
    """Whether a page point is in a region: a box, or a disc facing the viewer or the ceiling."""
    x, y, z = p.x, p.z, -p.y  # Blender to page
    if "box" in region:
        (x0, y0, z0), (x1, y1, z1) = region["box"]
        return x0 <= x <= x1 and y0 <= y <= y1 and z0 <= z <= z1
    cx, cy = region["centre"]
    r0, r1 = region.get("inner", 0.0), region["radius"]
    if region["facing"] == "front":
        return z >= FRONT + region.get("behind", -0.006) and r0 <= math.hypot(x - cx, y - cy) <= r1
    return y >= region["above"] and r0 <= math.hypot(x - cx, z - cy) <= r1


def cut(body, name, region):
    """Move the faces whose middles lie in a region into an object of their own."""
    bm = bmesh.new()
    bm.from_mesh(body.data)
    chosen = [f for f in bm.faces if inside(region, f.calc_center_median())]
    if not chosen:
        bm.free()
        print(f"part {name}: no faces in its region", flush=True)
        return None
    bm.faces.index_update()
    marked = {f.index for f in chosen}
    keep = bm.copy()
    bmesh.ops.delete(bm, geom=chosen, context="FACES")
    bm.to_mesh(body.data)
    bm.free()
    keep.faces.ensure_lookup_table()
    bmesh.ops.delete(keep, geom=[f for f in keep.faces if f.index not in marked], context="FACES")
    me = bpy.data.meshes.new(name)
    keep.to_mesh(me)
    keep.free()
    for m in body.data.materials:
        me.materials.append(m)
    print(f"part {name}: {len(me.polygons)} faces", flush=True)
    return k.link(bpy.data.objects.new(name, me))


def thin(obj, ratio):
    if ratio >= 1 or len(obj.data.polygons) < 64:
        return
    mod = obj.modifiers.new("thin", "DECIMATE")
    mod.ratio = ratio
    bpy.context.view_layer.objects.active = obj
    bpy.ops.object.modifier_apply(modifier=mod.name)


def triangles(obj):
    return sum(len(p.vertices) - 2 for p in obj.data.polygons)


def buttons(parts, regions):
    """A model may have its buttons moulded into the body, with no geometry of
    their own to cut: a plain eject and power button and the ring around the
    eject, at the regions' places on the front face, for whichever the cut
    found nothing."""
    face = k.material("xbox.matte", (0.004, 0.004, 0.004), rough=0.7)
    out = {}
    for name in ("eject", "power"):
        if parts.get(name) is None:
            cx, cy = regions[name]["centre"]
            out[name] = k.cylinder(name, regions[name]["radius"] * 0.8, 0.0015, (cx, cy, FRONT + 0.0008), face, segs=24)
    if parts.get("ring") is None:
        cx, cy = regions["ring"]["centre"]
        out["ring"] = k.cylinder("ring", regions["ring"]["radius"], 0.001, (cx, cy, FRONT + 0.0006), k.material("xbox.plain", (0.02, 0.05, 0.0), rough=0.4), segs=32)
    return out


def drawer(tray, door):
    """What the model has no need of: the drawer behind the door, and a dark slot in the body."""
    (x0, y0, _), (x1, y1, _) = door["box"]
    cx, cy, w = (x0 + x1) / 2, (y0 + y1) / 2, x1 - x0
    dark = k.material("xbox.tray", (0.02, 0.02, 0.022), rough=0.5)
    matte = k.material("xbox.matte", (0.006, 0.006, 0.006), rough=0.8)
    travel = LAYOUT["xbox"]["trayTravel"]
    parts = [k.box("slab", (w - 0.006, 0.006, travel + 0.01), (cx, cy - 0.004, FRONT - (travel + 0.01) / 2), dark, bevel=0.002),
             k.cylinder("well", 0.061, 0.0012, (cx, cy - 0.0006, FRONT - 0.066), matte, segs=64),
             k.cylinder("hub", 0.0074, 0.004, (cx, cy + 0.0006, FRONT - 0.066), dark, segs=24)]
    if tray is None:  # no door found: a plain one
        parts.insert(0, k.box("door", (w, y1 - y0, 0.004), (cx, cy, FRONT + 0.002), dark))
    out = k.join(([tray] if tray else []) + parts, "tray")
    k.set_origin(out, (cx, cy, FRONT))
    seat = k.group("disc_seat", (cx, cy + 0.0002, FRONT - 0.066))
    bpy.context.view_layer.update()
    world = seat.matrix_world.copy()
    seat.parent = out
    seat.matrix_world = world
    slot = k.box("slot", (w - 0.004, y1 - y0 - 0.003, 0.002), (cx, cy, FRONT - 0.004), matte)
    return out, seat, slot


def textures(limit):
    for img in bpy.data.images:
        if not img.size[0] or img.source not in ("FILE", "GENERATED"):
            continue
        big = max(img.size)
        if big > limit:
            img.scale(max(1, round(img.size[0] * limit / big)), max(1, round(img.size[1] * limit / big)))
        img.file_format = "PNG"
        if not img.packed_file:
            img.pack()


def preview(path, parts):
    """The parts in flat colours, from in front and above."""
    s = bpy.context.scene
    colours = {"body": (0.25, 0.25, 0.25), "tray": (0.1, 0.5, 1.0), "eject": (1.0, 0.2, 0.2), "ring": (1.0, 0.8, 0.1), "power": (0.8, 0.2, 1.0), "jewel": (0.2, 1.0, 0.3)}
    s.render.engine = "BLENDER_WORKBENCH"
    s.display.shading.light = "FLAT"
    s.display.shading.color_type = "OBJECT"
    for name, o in parts.items():
        o.color = (*colours.get(name, (0.5, 0.5, 0.5)), 1)
    cam = bpy.data.cameras.new("preview")
    cam.lens = 70
    o = k.link(bpy.data.objects.new("preview", cam))
    o.location = k.V(0.22, 0.3, 0.75)
    o.rotation_euler = (k.V(0, 0.05, 0) - o.location).to_track_quat("-Z", "Y").to_euler()
    s.camera = o
    s.render.resolution_x, s.render.resolution_y = 1200, 800
    s.render.image_settings.file_format = "PNG"
    s.render.filepath = path
    bpy.ops.render.render(write_still=True)
    bpy.data.objects.remove(o)


def credit(a):
    path = os.path.join(HERE, "..", "src", "roomCredits.json")
    rows = [r for r in json.load(open(path)) if r.get("for") != "console"]
    rows.insert(0, {"for": "console", "what": a.title, "by": a.author, "licence": a.licence, "href": a.href, "licenceHref": a.licence_href})
    with open(path, "w") as f:
        f.write("[\n" + ",\n".join("  " + json.dumps(r, ensure_ascii=False) for r in rows) + "\n]\n")


if __name__ == "__main__":
    ap = argparse.ArgumentParser()
    ap.add_argument("--src", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--turn", type=int, default=None, choices=(0, 180))
    ap.add_argument("--flip", action="store_true")
    ap.add_argument("--tris", type=int, default=60000)
    ap.add_argument("--texture", type=int, default=1024)
    ap.add_argument("--parts", default=os.path.join(HERE, "xbox_parts.json"))
    ap.add_argument("--title", default="")
    ap.add_argument("--author", default="")
    ap.add_argument("--licence", default="CC BY 4.0")
    ap.add_argument("--href", default="")
    ap.add_argument("--licence-href", default="https://creativecommons.org/licenses/by/4.0/")
    a = k.args(ap)
    regions = json.load(open(a.parts))
    k.reset()
    os.makedirs(a.out, exist_ok=True)
    body = load(find(a.src))
    orient(body, regions, a.turn, a.flip)
    before = triangles(body)
    parts = {"body": body}
    for name in PARTS:
        part = cut(body, name, regions[name])
        # A face or two caught at a region's edge is a sliver, not a part.
        if part and len(part.data.polygons) >= 8:
            parts[name] = part
    parts.update(buttons(parts, regions))
    ratio = min(1.0, a.tris / max(1, before))
    for o in parts.values():
        thin(o, ratio)
    parts["tray"], seat, slot = drawer(parts.get("tray"), regions["tray"])
    parts["body"] = k.join([body, slot], "body")
    if "ring" in parts:  # the page colours this light itself
        parts["ring"].data.materials.clear()
        parts["ring"].data.materials.append(k.material("xbox.ring", (0.02, 0.05, 0.0), rough=0.4, emit=(0.5, 0.88, 0.0), emit_strength=3.0))
    textures(a.texture)
    print(f"triangles: {before} in, {sum(triangles(o) for o in parts.values())} out", flush=True)
    k.export_glb(os.path.join(a.out, "xbox.glb"), [*parts.values(), seat])
    preview(os.path.join(a.out, "xbox-parts.png"), parts)
    if a.title:
        credit(a)
