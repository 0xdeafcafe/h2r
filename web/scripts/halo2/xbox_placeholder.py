"""The stand-in console: the 2001 Xbox's footprint (324 x 265 x 100 mm) with
the parts the page moves and lights, under the names xbox_import.py gives the
real model (docs/apps/h2-web/web-room.md, "The console").

    blender -b --python web/halo2/scripts/xbox_placeholder.py -- --out DIR

Writes DIR/xbox.glb: Y up, front toward +Z, the origin under the middle of
the footprint. Nodes: body, tray (slides toward +Z to open; its child
disc_seat is where a disc lies), eject, power, ring (the light around
eject), jewel.
"""

import argparse
import os
import sys

import bpy

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import room_kit as k  # noqa: E402

W, H, D = 0.324, 0.100, 0.265
FRONT = D / 2
TRAY = (-0.073, 0.058)   # the door's middle on the front face
EJECT = (0.024, 0.061)
POWER = (0.024, 0.037)


def build():
    shell = k.material("xbox.shell", (0.012, 0.012, 0.013), rough=0.42)
    matte = k.material("xbox.matte", (0.006, 0.006, 0.006), rough=0.8)
    gloss = k.material("xbox.gloss", (0.004, 0.004, 0.004), rough=0.12)
    tray_m = k.material("xbox.tray", (0.02, 0.02, 0.022), rough=0.5)
    mark = k.material("xbox.mark", (0.33, 0.33, 0.33), rough=0.4)
    ring_m = k.material("xbox.ring", (0.02, 0.05, 0.0), rough=0.4, emit=(0.5, 0.88, 0.0), emit_strength=3.0)
    jewel_m = k.material("xbox.jewel", (0.16, 0.62, 0.02), rough=0.1, coat=1.0, emit=(0.2, 0.55, 0.0), emit_strength=0.25)

    parts = [k.box("shell", (W, 0.066, D), (0, 0.041, 0), shell, bevel=0.011, segs=3),
             k.box("base", (W - 0.03, 0.01, D - 0.03), (0, 0.005, 0), matte, bevel=0.003)]
    for side in (-1, 1):  # the ribs down both sides
        for i in range(9):
            parts.append(k.box("rib", (0.004, 0.044, 0.012), (side * (W / 2 + 0.0004), 0.041, -0.1 + i * 0.022), matte))
    # The raised X across the lid.
    a, b, t, cx, cz = W / 2 - 0.004, D / 2 - 0.004, 0.062, 0.07, 0.045
    outline = [(-a, b - t), (-a, b), (-a + t, b), (0, cz), (a - t, b), (a, b), (a, b - t), (cx, 0),
               (a, -b + t), (a, -b), (a - t, -b), (0, -cz), (-a + t, -b), (-a, -b), (-a, -b + t), (-cx, 0)]
    parts.append(k.prism("x", outline, 0.016, (0, 0.072, 0), shell, bevel=0.003))
    parts.append(k.cylinder("jewel_seat", 0.051, 0.006, (0, 0.091, 0), gloss, segs=48, radius2=0.049))
    # The front: a gloss panel, the slot the tray leaves, four controller ports.
    parts.append(k.box("panel", (0.3, 0.05, 0.003), (0, 0.046, FRONT - 0.0008), gloss))
    parts.append(k.box("slot", (0.142, 0.018, 0.002), (TRAY[0], TRAY[1], FRONT - 0.0002), matte))
    for px in (-0.118, -0.062, 0.07, 0.126):
        parts.append(k.box("port", (0.036, 0.014, 0.004), (px, 0.026, FRONT + 0.0004), matte, bevel=0.0015))
    body = k.join(parts, "body")

    door = k.box("door", (0.146, 0.021, 0.004), (TRAY[0], TRAY[1], FRONT + 0.0022), gloss)
    slab = k.box("slab", (0.14, 0.006, 0.128), (TRAY[0], TRAY[1] - 0.004, FRONT - 0.064), tray_m, bevel=0.002)
    well = k.cylinder("well", 0.061, 0.0012, (TRAY[0], TRAY[1] - 0.0006, FRONT - 0.066), matte, segs=64)
    hub = k.cylinder("hub", 0.0074, 0.004, (TRAY[0], TRAY[1] + 0.0006, FRONT - 0.066), gloss, segs=24)
    word = k.text("word", "XBOX", 0.0085, (TRAY[0] - 0.04, TRAY[1], FRONT + 0.0043), mark)
    tray = k.join([door, slab, well, hub, word], "tray")
    k.set_origin(tray, (TRAY[0], TRAY[1], FRONT))
    seat = k.group("disc_seat", (TRAY[0], TRAY[1] + 0.0002, FRONT - 0.066))
    bpy.context.view_layer.update()
    world = seat.matrix_world.copy()
    seat.parent = tray
    seat.matrix_world = world

    eject = k.cylinder("eject", 0.0085, 0.004, (EJECT[0], EJECT[1], FRONT + 0.0012), gloss, axis="z")
    ring = k.torus("ring", 0.0103, 0.0013, (EJECT[0], EJECT[1], FRONT + 0.002), ring_m)
    power = k.join([k.cylinder("power", 0.0062, 0.004, (POWER[0], POWER[1], FRONT + 0.0012), gloss, axis="z"),
                    k.torus("power_rim", 0.0072, 0.0007, (POWER[0], POWER[1], FRONT + 0.002), matte)], "power")
    jewel = k.sphere("jewel", 0.046, (0, 0.094, 0), jewel_m, scale=(1, 0.16, 1), segs=40)
    for o, at in ((eject, (EJECT[0], EJECT[1], FRONT)), (power, (POWER[0], POWER[1], FRONT)), (ring, (EJECT[0], EJECT[1], FRONT))):
        k.set_origin(o, at)
    return [body, tray, seat, eject, power, ring, jewel]


if __name__ == "__main__":
    ap = argparse.ArgumentParser()
    ap.add_argument("--out", required=True)
    a = k.args(ap)
    k.reset()
    os.makedirs(a.out, exist_ok=True)
    k.export_glb(os.path.join(a.out, "xbox.glb"), build())
