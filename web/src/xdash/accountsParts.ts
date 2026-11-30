// The account selection panel's parts (accountselection.xip): every shape accountselection.xip's panel draws, in the kinds
// parts.ts builds, each in its mesh's own coordinates. The numbers are measured
// from the retail meshes (THIRD_PARTIES.md) with the xdash reference kit's tools
// (docs/live/web/notes/2026-11-30-account-list.md): each flat piece's
// face ring, simplified to a few dozen points at most. All are thin along y,
// thickness from `lo` to `hi`. No retail mesh ships; the surfaces are this
// project's.

import type { Mask } from "./filesMasks";
import type { Part } from "./parts";

export const ACCOUNTS_PARTS: Record<string, Part> = {
  // menubutton_01 [data] (accountselection.xip menubutton_01-FACES.xm, the face ring; menubutton_02..04 identical in bounds, vertices and UVs; UVs planar: u = 0.08543 x + 0.7457, v = 0.7925 z + 0.552, checked at all 12 distinct vertices)
  as_menubutton: { kind: "plate", axes: "xz", lo: 0, hi: 0.2, uv: { u: [[-8.723, 0.0005], [2.971, 0.9995]], v: [0.552, 0.7925] }, outline: [[2.968, 0.564], [2.97, -0.202], [2.47, -0.696], [-8.718, -0.696], [-8.722, 0.206], [-8.374, 0.56]] },
  // panel_header [data] (accountselection.xip panel_header-FACES.xm, the face ring at y 0 and -0.75, equal; the mesh bounds sit 0.14 outside it, the rounded edge)
  as_panel_header: { kind: "plate", axes: "xz", lo: -0.75, hi: 0, outline: [[11.91, 0.176], [12.78, -0.688], [13.8, 0.336], [12.55, 1.59], [8.556, 1.59], [8.056, 2.11], [-0.572, 2.158], [-2.164, 0.508], [-1.13, -0.55], [-0.504, -0.574], [0.228, 0.174]] },
  // panel_support_02 [data] (accountselection.xip panel_support_02-FACES.xm, the face ring at y 0 and -1.05, equal; the two 28-point circular holes as [x, z, r] (mean radius of their points); edges stepped 0.35 in y by the retail bevel)
  as_panel_support_02: { kind: "plate", axes: "xz", lo: -1.05, hi: 0, outline: [[3.02, -0.552], [5.544, -0.56], [6.338, 0.188], [5.252, 1.276], [3.484, 1.274], [2.948, 1.846], [-0.56, 1.856], [0.128, 1.176], [1.32, 1.17]], holes: [[4.564, 0.469, 0.301], [3.936, 0.469, 0.301]] },
  // panel_support_03 [data] (accountselection.xip panel_support_03-FACES.xm, the face ring at y 0 and -1.05, equal; the two 28-point circular holes as [x, z, r] (mean radius of their points); edges stepped 0.35 in y by the retail bevel)
  as_panel_support_03: { kind: "plate", axes: "xz", lo: -1.05, hi: 0, outline: [[-4.36, 0.88], [7.186, 0.87], [6.518, 0.2], [-0.214, 0.2], [-1.286, -0.84], [-5.092, -0.834], [-5.094, 0.186], [-4.358, 0.758]], holes: [[-3.212, 0.315, 0.257], [-3.212, -0.305, 0.258]] },
  // arrow_up [data] (accountselection.xip arrow_up-FACES.xm, the face ring, flat at y 0 (zero thickness, as message_metapanel_back))
  as_arrow_up: { kind: "plate", axes: "xz", lo: 0, hi: 0, outline: [[0.412, -0.22], [0.684, -0.22], [0.29, 0.534], [-0.096, -0.218], [0.174, -0.218], [0.292, 0.012]] },
  // arrow_down [data] (accountselection.xip arrow_down-FACES.xm, the face ring, flat at y 0 (zero thickness, as message_metapanel_back))
  as_arrow_down: { kind: "plate", axes: "xz", lo: 0, hi: 0, outline: [[0.412, -0.22], [0.684, -0.22], [0.29, 0.534], [-0.096, -0.218], [0.174, -0.218], [0.292, 0.012]] },
  // panel_backing [data] (accountselection.xip panel_backing-FACES.xm, the 17 vertices of the one face in order, flat at y 0; the mask is in ACCOUNTS_MASKS; hi 0.02 is the project slab as MEM_L2_header_backing)
  as_panel_backing: { kind: "plate", axes: "xz", lo: 0, hi: 0.02, outline: [[9.193, 15.15], [9.148, 5.937], [8.572, 5.254], [8.613, 0.992], [6.0, -1.588], [2.827, -1.579], [0.943, 0.275], [-0.244, 0.264], [-2.073, 2.43], [-2.203, 9.772], [-3.427, 11.06], [-3.421, 15.34], [-1.949, 15.3], [-0.917, 14.13], [6.097, 14.2], [6.137, 15.63], [7.461, 16.8]] },
  // Icon_live [data] (accountselection.xip Icon_live-FACES.xm, the ring: the face ring at y 0 and 0.025, the outer 28-point circle (r 0.2749) with the inner circle (r 0.2438) as a hole)
  as_icon_live: { kind: "plate", axes: "xz", lo: 0, hi: 0.025, outline: [[0.268, 0.062], [0.274, 0.0], [0.268, -0.062], [0.246, -0.12], [0.214, -0.172], [0.172, -0.214], [0.12, -0.246], [0.062, -0.268], [0.0, -0.274], [-0.062, -0.268], [-0.12, -0.246], [-0.172, -0.214], [-0.214, -0.172], [-0.246, -0.12], [-0.268, -0.062], [-0.274, 0.0], [-0.268, 0.062], [-0.246, 0.12], [-0.214, 0.172], [-0.172, 0.214], [-0.12, 0.246], [-0.062, 0.268], [0.0, 0.274], [0.062, 0.268], [0.12, 0.246], [0.172, 0.214], [0.214, 0.172], [0.246, 0.12]], polyHoles: [[[0.238, 0.056], [0.244, 0.0], [0.238, -0.056], [0.218, -0.108], [0.19, -0.152], [0.152, -0.19], [0.108, -0.218], [0.056, -0.238], [0.0, -0.244], [-0.056, -0.238], [-0.108, -0.218], [-0.152, -0.19], [-0.19, -0.152], [-0.218, -0.108], [-0.238, -0.056], [-0.244, 0.0], [-0.238, 0.056], [-0.218, 0.108], [-0.19, 0.152], [-0.152, 0.19], [-0.108, 0.218], [-0.056, 0.238], [0.0, 0.244], [0.056, 0.238], [0.108, 0.218], [0.152, 0.19], [0.19, 0.152], [0.218, 0.108]]] },
  // Icon_live [data] (accountselection.xip Icon_live-FACES.xm, the 3-point island inside the ring, same face rings)
  as_icon_live_tri: { kind: "plate", axes: "xz", lo: 0, hi: 0.025, outline: [[-0.042, 0.19], [0.13, -0.05], [-0.086, -0.05]] },
  // Icon_live [data] (accountselection.xip Icon_live-FACES.xm, the small circle island (r 0.054, centre x 0.026 z -0.122), the 28-point ring simplified to 16 points)
  as_icon_live_dot: { kind: "plate", axes: "xz", lo: 0, hi: 0.025, outline: [[0.026, -0.068], [0.05, -0.074], [0.068, -0.088], [0.074, -0.098], [0.08, -0.122], [0.074, -0.146], [0.06, -0.164], [0.05, -0.17], [0.026, -0.176], [0.002, -0.17], [-0.008, -0.164], [-0.022, -0.146], [-0.028, -0.122], [-0.022, -0.098], [-0.016, -0.088], [0.002, -0.074]] },
};

/** The panel backing's mask (PanelBacking_03 on panel_backing): panel_select.xbx's
 * 50% contour [data] (accountselection.xip panel_select.xbx; 256 x 256 DXT3, peak
 * 255, 24 points in UV, feathered over 11-18 texels) carried into the mesh's x and z
 * through its UVs, triangle by triangle, and each edge's feather the same way
 * (maskpoly.py). */
export const ACCOUNTS_MASKS: Record<string, Mask> = {
  as_panel_backing: {
    peak: 1,
    // panel_select on panel_backing: its 50% contour carried from UV to x, z through the mesh (x -3.427..9.193, z -1.588..16.8)
    polygon: [[3.337, 13.906], [5.871, 13.909], [6.416, 15.663], [6.846, 16.11], [7.197, 16.358], [7.856, 16.101], [8.835, 14.761], [8.825, 9.773], [8.751, 6.301], [8.251, 5.066], [8.204, 1.116], [5.781, -1.184], [3.562, -1.259], [2.783, -1.12], [1.096, 0.488], [-0.115, 0.721], [-1.634, 2.45], [-1.806, 2.999], [-2.078, 9.774], [-3.155, 11.555], [-3.216, 14.577], [-3.015, 14.994], [-2.198, 14.893], [-0.834, 13.821]],
    feather: [0.861, 1.002, 0.865, 0.884, 0.871, 0.817, 0.73, 0.774, 0.945, 0.814, 0.84, 0.775, 0.83, 0.778, 0.789, 0.871, 0.883, 0.814, 0.796, 0.698, 1.055, 0.889, 0.853, 0.863],
  },
};
