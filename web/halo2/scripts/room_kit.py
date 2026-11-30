"""Modelling helpers shared by the Xbox room's Blender scripts (room.py,
xbox_placeholder.py, xbox_import.py; docs/apps/h2-web/web-room.md).

Callers work in the page's frame: +X right, +Y up, +Z toward the viewer,
metres. `V` turns a point of that frame into Blender's (+Z up, -Y toward
the viewer). A turn about the page's +Y is the same angle about Blender's +Z.
"""

import math

import bmesh
import bpy
from mathutils import Matrix, Vector


def V(x, y, z):
    return Vector((x, -z, y))


def reset():
    """An empty file: no objects, meshes, materials or images."""
    bpy.ops.wm.read_factory_settings(use_empty=True)


def link(obj, parent=None):
    bpy.context.scene.collection.objects.link(obj)
    if parent is not None:
        obj.parent = parent
    return obj


def group(name, at=(0, 0, 0), turn=0.0, parent=None):
    """An empty to hang parts on, at a point and turned about the page's +Y."""
    e = bpy.data.objects.new(name, None)
    e.location = V(*at)
    e.rotation_euler = (0, 0, turn)
    return link(e, parent)


def material(name, color, rough=0.6, metal=0.0, emit=None, emit_strength=1.0, finish="matte", coat=0.0):
    """A plain Principled material. `finish` names the page's material for
    the surface once it is baked: matte, satin or gloss (room.ts, FINISH)."""
    m = bpy.data.materials.new(name)
    m.use_nodes = True
    p = m.node_tree.nodes["Principled BSDF"]
    p.inputs["Base Color"].default_value = (*color, 1)
    p.inputs["Roughness"].default_value = rough
    p.inputs["Metallic"].default_value = metal
    if coat:
        p.inputs["Coat Weight"].default_value = coat
        p.inputs["Coat Roughness"].default_value = 0.05
    if emit is not None:
        p.inputs["Emission Color"].default_value = (*emit, 1)
        p.inputs["Emission Strength"].default_value = emit_strength
    m["finish"] = finish
    return m


def _finish(bm, name, mat, at, turn, parent, smooth):
    me = bpy.data.meshes.new(name)
    bm.to_mesh(me)
    bm.free()
    if smooth:
        for p in me.polygons:
            p.use_smooth = True
        me.set_sharp_from_angle(angle=math.radians(smooth))
    if mat is not None:
        me.materials.append(mat)
    o = bpy.data.objects.new(name, me)
    o.location = V(*at)
    o.rotation_euler = (0, 0, turn)
    return link(o, parent)


def box(name, size, at, mat, turn=0.0, bevel=0.0, segs=2, parent=None, taper=None):
    """A box `size` = (width, height, depth) centred on `at`. `taper` =
    (sx, sy) scales its back face, for a CRT's rear shell."""
    w, h, d = size
    bm = bmesh.new()
    bmesh.ops.create_cube(bm, size=1.0)
    bmesh.ops.scale(bm, vec=(w, d, h), verts=bm.verts)
    if taper:
        for v in bm.verts:
            if v.co.y > 0:  # Blender +Y is away from the viewer
                v.co.x *= taper[0]
                v.co.z *= taper[1]
    if bevel > 0:
        bmesh.ops.bevel(bm, geom=bm.edges[:], offset=bevel, segments=segs, affect="EDGES", profile=0.5)
    return _finish(bm, name, mat, at, turn, parent, 40 if bevel > 0 else 0)


def cylinder(name, radius, height, at, mat, axis="y", segs=32, radius2=None, parent=None, turn=0.0, caps=True):
    """A cylinder or cone frustum along the page's `axis` (y is upright)."""
    bm = bmesh.new()
    bmesh.ops.create_cone(bm, cap_ends=caps, segments=segs, radius1=radius, radius2=radius if radius2 is None else radius2, depth=height)
    if axis == "z":  # along the viewer's axis
        bmesh.ops.rotate(bm, cent=(0, 0, 0), matrix=Matrix.Rotation(math.pi / 2, 3, "X"), verts=bm.verts)
    elif axis == "x":
        bmesh.ops.rotate(bm, cent=(0, 0, 0), matrix=Matrix.Rotation(math.pi / 2, 3, "Y"), verts=bm.verts)
    return _finish(bm, name, mat, at, turn, parent, 50)


def lathe(name, profile, at, mat, segs=40, parent=None):
    """Spin a profile of (radius, height) pairs about the upright axis."""
    bm = bmesh.new()
    rings = []
    for r, y in profile:
        rings.append([bm.verts.new((r * math.cos(a), r * math.sin(a), y)) for a in (2 * math.pi * i / segs for i in range(segs))])
    for a, b in zip(rings, rings[1:]):
        for i in range(segs):
            j = (i + 1) % segs
            bm.faces.new((a[i], a[j], b[j], b[i]))
    bmesh.ops.remove_doubles(bm, verts=bm.verts, dist=1e-6)
    bmesh.ops.recalc_face_normals(bm, faces=bm.faces)
    return _finish(bm, name, mat, at, 0.0, parent, 60)


def torus(name, major, minor, at, mat, axis="z", parent=None, segs=40, ring=10):
    bm = bmesh.new()
    rows = []
    for i in range(segs):
        a = 2 * math.pi * i / segs
        rows.append([bm.verts.new(((major + minor * math.cos(b)) * math.cos(a), (major + minor * math.cos(b)) * math.sin(a), minor * math.sin(b)))
                     for b in (2 * math.pi * k / ring for k in range(ring))])
    for i in range(segs):
        for k in range(ring):
            bm.faces.new((rows[i][k], rows[(i + 1) % segs][k], rows[(i + 1) % segs][(k + 1) % ring], rows[i][(k + 1) % ring]))
    if axis == "z":
        bmesh.ops.rotate(bm, cent=(0, 0, 0), matrix=Matrix.Rotation(math.pi / 2, 3, "X"), verts=bm.verts)
    bmesh.ops.recalc_face_normals(bm, faces=bm.faces)
    return _finish(bm, name, mat, at, 0.0, parent, 60)


def sphere(name, radius, at, mat, scale=(1, 1, 1), parent=None, segs=24, turn=0.0):
    """A UV sphere scaled (x, y, z) in the page's frame."""
    bm = bmesh.new()
    bmesh.ops.create_uvsphere(bm, u_segments=segs, v_segments=segs // 2, radius=radius)
    bmesh.ops.scale(bm, vec=(scale[0], scale[2], scale[1]), verts=bm.verts)
    return _finish(bm, name, mat, at, turn, parent, 80)


def prism(name, outline, height, at, mat, bevel=0.0, parent=None, turn=0.0):
    """Extrude a flat outline of (x, z) page points upward by `height`."""
    bm = bmesh.new()
    face = bm.faces.new([bm.verts.new((x, -z, 0)) for x, z in outline])
    top = bmesh.ops.extrude_face_region(bm, geom=[face])
    bmesh.ops.translate(bm, vec=(0, 0, height), verts=[g for g in top["geom"] if isinstance(g, bmesh.types.BMVert)])
    bmesh.ops.recalc_face_normals(bm, faces=bm.faces)
    if bevel > 0:
        bmesh.ops.bevel(bm, geom=bm.edges[:], offset=bevel, segments=2, affect="EDGES", profile=0.5)
    return _finish(bm, name, mat, at, turn, parent, 40 if bevel > 0 else 0)


def tube(name, points, radius, mat, parent=None, sides=8):
    """A round lead through page points."""
    cu = bpy.data.curves.new(name, "CURVE")
    cu.dimensions = "3D"
    cu.bevel_depth = radius
    cu.bevel_resolution = max(1, sides // 4)
    cu.resolution_u = 8
    sp = cu.splines.new("NURBS")
    sp.points.add(len(points) - 1)
    for p, q in zip(sp.points, points):
        p.co = (*V(*q), 1)
    sp.use_endpoint_u = True
    sp.order_u = 4
    o = link(bpy.data.objects.new(name, cu), parent)
    cu.materials.append(mat)
    return to_mesh(o)


def text(name, body, height, at, mat, parent=None, extrude=0.0004, turn=0.0, facing="front"):
    """Flat lettering standing on the page's XY plane (`facing` front), or
    lying on XZ (`facing` up), centred on `at`."""
    cu = bpy.data.curves.new(name, "FONT")
    cu.body = body
    cu.size = height
    cu.align_x = "CENTER"
    cu.align_y = "CENTER"
    cu.extrude = extrude
    o = link(bpy.data.objects.new(name, cu), parent)
    cu.materials.append(mat)
    o.location = V(*at)
    o.rotation_euler = (math.pi / 2 if facing == "front" else 0, 0, turn)
    return to_mesh(o)


def to_mesh(obj):
    """A mesh object in place of a curve or text object."""
    bpy.context.view_layer.update()
    graph = bpy.context.evaluated_depsgraph_get()
    mesh = bpy.data.meshes.new_from_object(obj.evaluated_get(graph))
    out = bpy.data.objects.new(obj.name, mesh)
    out.location, out.rotation_euler = obj.location.copy(), obj.rotation_euler.copy()
    link(out, obj.parent)
    bpy.data.objects.remove(obj)
    for p in mesh.polygons:
        p.use_smooth = True
    return out


def join(objs, name):
    """Join meshes into the first, keeping their world placement."""
    objs = [o for o in objs if o.type == "MESH"]
    if len(objs) == 1:
        objs[0].name = objs[0].data.name = name
        return objs[0]
    bpy.ops.object.select_all(action="DESELECT")
    for o in objs:
        o.select_set(True)
    bpy.context.view_layer.objects.active = objs[0]
    bpy.ops.object.join()
    out = bpy.context.view_layer.objects.active
    out.name = name
    out.data.name = name
    return out


def children(root):
    out = []
    for c in root.children:
        out.append(c)
        out.extend(children(c))
    return out


def args(parser):
    """Parse what follows `--` on Blender's command line."""
    import sys
    argv = sys.argv[sys.argv.index("--") + 1:] if "--" in sys.argv else []
    return parser.parse_args(argv)


def set_origin(obj, point):
    """Move a mesh object's origin to a page point without moving its surface."""
    bpy.context.view_layer.update()
    world = obj.matrix_world.copy()
    local = world.inverted() @ V(*point)
    obj.data.transform(Matrix.Translation(-local))
    obj.matrix_world = world @ Matrix.Translation(local)
    bpy.context.view_layer.update()


def export_glb(path, objs):
    """Write the objects (and nothing else) as a Y-up GLB."""
    bpy.ops.object.select_all(action="DESELECT")
    for o in objs:
        o.select_set(True)
    bpy.ops.export_scene.gltf(filepath=path, export_format="GLB", use_selection=True, export_yup=True,
                              export_apply=True, export_extras=True, export_cameras=False, export_lights=False,
                              export_animations=False)


def quad(name, corners, mat, facing, parent=None, uv=False):
    """One flat face through four page points, wound to face along `facing`.
    With `uv`, a "src" layer maps the corners (0,0) (1,0) (1,1) (0,1)."""
    pts = [V(*c) for c in corners]
    uvs = [(0, 0), (1, 0), (1, 1), (0, 1)]
    normal = (pts[1] - pts[0]).cross(pts[2] - pts[0])
    if normal.dot(V(*facing)) < 0:
        pts.reverse()
        uvs.reverse()
    bm = bmesh.new()
    face = bm.faces.new([bm.verts.new(p) for p in pts])
    if uv:
        layer = bm.loops.layers.uv.new("src")
        for loop, st in zip(face.loops, uvs):
            loop[layer].uv = st
    return _finish(bm, name, mat, (0, 0, 0), 0.0, parent, 0)


def picture(name, size, at, mat, facing="front", parent=None, turn=0.0):
    """An upright (or, with `facing` up, flat) sheet carrying an image: the
    image's left edge at -X and its top at +Y (or away from the viewer)."""
    w, h = size
    bm = bmesh.new()
    if facing == "front":
        pts = [(-w / 2, 0, -h / 2), (w / 2, 0, -h / 2), (w / 2, 0, h / 2), (-w / 2, 0, h / 2)]
    else:
        pts = [(-w / 2, -h / 2, 0), (w / 2, -h / 2, 0), (w / 2, h / 2, 0), (-w / 2, h / 2, 0)]
    face = bm.faces.new([bm.verts.new(p) for p in pts])
    layer = bm.loops.layers.uv.new("src")
    for loop, st in zip(face.loops, [(0, 0), (1, 0), (1, 1), (0, 1)]):
        loop[layer].uv = st
    return _finish(bm, name, mat, at, turn, parent, 0)


def frame(name, outer, inner, depth, at, mat, bevel=0.0, drop=0.0, parent=None, turn=0.0):
    """A flat ring facing the viewer: an `outer` (w, h) rectangle with an
    `inner` (w, h) opening whose middle sits `drop` above the outer's, `depth`
    thick, its front face at `at`."""
    ow, oh = outer[0] / 2, outer[1] / 2
    iw, ih = inner[0] / 2, inner[1] / 2
    bm = bmesh.new()

    def loop(w, h, cy, y):
        return [bm.verts.new((sx * w, y, cy + sz * h)) for sx, sz in ((-1, -1), (1, -1), (1, 1), (-1, 1))]

    fo, fi = loop(ow, oh, 0, 0), loop(iw, ih, drop, 0)
    bo, bi = loop(ow, oh, 0, depth), loop(iw, ih, drop, depth)
    for i in range(4):
        j = (i + 1) % 4
        bm.faces.new((fo[i], fo[j], fi[j], fi[i]))   # front
        bm.faces.new((bo[j], bo[i], bi[i], bi[j]))   # back
        bm.faces.new((fo[j], fo[i], bo[i], bo[j]))   # outer wall
        bm.faces.new((fi[i], fi[j], bi[j], bi[i]))   # opening wall
    bmesh.ops.recalc_face_normals(bm, faces=bm.faces)
    if bevel > 0:
        bmesh.ops.bevel(bm, geom=bm.edges[:], offset=bevel, segments=2, affect="EDGES", profile=0.5)
    return _finish(bm, name, mat, at, turn, parent, 40 if bevel > 0 else 0)
