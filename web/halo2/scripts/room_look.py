"""Measure the look the Xbox room's stills are rendered with, for the page to
repeat (docs/apps/h2-web/web-room.md, "The light").

    blender -b --python web/halo2/scripts/room_look.py

room.py renders with Blender's AgX view and the look named in its LIGHT
table. three.js has an AgX of its own, a little brighter than Blender's, and
none of Blender's looks, so web/halo2/src/roomGrade.ts bends three's AgX to
Blender's result with a curve over AgX's log encoding. This prints that
curve as a table, and a few colours as Blender displays them, to check the
page's result against.

A grey ramp, even in the log encoding, goes through Blender's display
transform with the look. Each entry of the table is the log value at which
three's own contrast curve gives the same grey.
"""

import os
import tempfile

import bpy
import numpy as np

LOOK = "AgX - Punchy"
STEPS = 40
N = 4096
LOW, HIGH = -12.47393, 4.026069  # AgX's log2 range, as three.js has it
SWATCHES = [(0.15, 0.045, 0.004), (0.3, 0.1, 0.01), (0.05, 0.015, 0.0015), (1.0, 0.3, 0.03), (0.6, 0.5, 0.4), (0.02, 0.1, 0.01)]


def three_contrast(x):
    """agxDefaultContrastApprox, from three's tonemapping_pars_fragment."""
    x2 = x * x
    x4 = x2 * x2
    return 15.5 * x4 * x2 - 40.14 * x4 * x + 31.96 * x4 - 6.868 * x2 * x + 0.4298 * x2 + 0.1191 * x - 0.00232


def displayed(rgb):
    """Linear Rec.709 colours as Blender shows them: (n, 3) in, display values out."""
    n = len(rgb)
    img = bpy.data.images.new("in", n, 1, alpha=False, float_buffer=True)
    img.colorspace_settings.name = "Linear Rec.709"
    px = np.ones((1, n, 4), np.float32)
    px[0, :, :3] = rgb
    img.pixels.foreach_set(px.ravel())
    s = bpy.context.scene
    s.view_settings.view_transform = "AgX"
    s.view_settings.look = LOOK
    s.render.image_settings.file_format = "PNG"
    s.render.image_settings.color_depth = "16"
    path = os.path.join(tempfile.gettempdir(), "h2r-room-look.png")
    img.save_render(path, scene=s)
    back = bpy.data.images.load(path)
    back.colorspace_settings.name = "Non-Color"
    out = np.empty(n * 4, np.float32)
    back.pixels.foreach_get(out)
    bpy.data.images.remove(back)
    bpy.data.images.remove(img)
    os.remove(path)
    return out.reshape(n, 4)[:, :3].astype(np.float64)


x = (np.arange(N) + 0.5) / N
grey = displayed(np.repeat((2.0 ** (LOW + x * (HIGH - LOW)))[:, None], 3, axis=1))[:, 0]
# three shows contrast(x) ** 2.2 through the sRGB curve; find the x that shows each grey.
linear = np.where(grey <= 0.04045, grey / 12.92, ((grey + 0.055) / 1.055) ** 2.4)
want = linear ** (1 / 2.2)
dense = np.linspace(0, 1, 20001)
curve = np.maximum.accumulate(three_contrast(dense))
knots = np.linspace(0, 1, STEPS + 1)
table = np.interp(np.interp(knots, x, want), curve, dense)
shown = np.interp(np.interp(x, knots, table), dense, curve) ** 2.2
shown = np.where(shown <= 0.0031308, shown * 12.92, 1.055 * shown ** (1 / 2.4) - 0.055)
print(f"// {LOOK}, {STEPS} steps; a grey strays at most {np.abs(shown - grey).max():.4f} of the display's range")
print("[" + ", ".join(f"{v:.4f}" for v in table) + "]")
print("// swatches: linear colour, then what Blender displays (0 to 255)")
for c, v in zip(SWATCHES, displayed(np.array(SWATCHES))):
    print(f"[[{c[0]}, {c[1]}, {c[2]}], [{v[0] * 255:.1f}, {v[1] * 255:.1f}, {v[2] * 255:.1f}]],")
