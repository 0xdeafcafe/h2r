// The Live Today screen's parts (docs/live/web/xdash/account.md, "The scene"): every mesh of the
// retail signed-in Xbox Live page (livetoday.xip, the 5960 dashboard;
// THIRD_PARTIES.md), in the kinds parts.ts builds, keyed by the mesh's name
// without "-FACES.xm". The numbers are measured sizes of the retail meshes in
// their own coordinates (the scene's transforms are the layout's): an outline
// traced round each flat piece and simplified to a few points, the profile of
// its edge, a centreline per wire, a centre and radius per ball. No retail
// mesh ships; the surfaces are this project's. How each number was measured
// is in docs/live/web/notes/2026-11-30-live-today.md.
//
// Tools: mesh.py (bounds, vertices, UVs), trace.py (the outline of the faces
// facing along y, Douglas-Peucker simplified, holes, the linear UV fit), and
// the measuring scripts of the note (an outline at one height, a mesh's
// edge profile, ring centres along a tube, a sphere fit).

import type { Part } from "./parts";

type V2 = readonly [number, number];

/** The edge of `mainpanel` and `Line06` [data]: a straight wall 0.05 high,
 * then two steps in to 0.05 at the top face (the vertices' inset from the
 * bottom outline at each of the mesh's four heights, the same to 0.003 all
 * round). */
const EDGE_PANEL: V2[] = [[0, 0], [0, 0.05], [0.02, 0.08], [0.05, 0.1]];

/** The edge of `top_panel` and `footer` [data]: a quarter round about 0.19
 * across and 0.175 high over a wall from 0.034 to 0.056, measured as inset
 * against height down one cross-section of each (top_panel at x −2.988,
 * footer at x 0 and at its right end; the two agree to 0.002). The bottom
 * corner's last step, to (0.02, 0), is by-eye: the bottom face's nearest
 * vertex is at inset 0.077. */
const EDGE_FALLOFF: V2[] = [
  [0.02, 0], [0.005, 0.011], [0.002, 0.022], [0, 0.045], [0.003, 0.068], [0.009, 0.09], [0.02, 0.112], [0.034, 0.132],
  [0.05, 0.152], [0.069, 0.17], [0.09, 0.186], [0.112, 0.2], [0.135, 0.211], [0.146, 0.216], [0.19, 0.22],
];

/** The menu bars' edge [data]: round all over, 0.085 in from the widest
 * outline at the bottom and top faces, the side straight from 0.084 to 0.102
 * (the vertices of the cross-section at x −1.832, the same on all four). */
const EDGE_BAR: V2[] = [[0.085, 0], [0.043, 0.011], [0.012, 0.042], [0, 0.084], [0, 0.102], [0.012, 0.145], [0.043, 0.176], [0.085, 0.187]];

/** A menu bar's outline [data]: the convex hull of the mesh in x, z (its
 * widest, at heights 0.084 to 0.102), the pod end's corners rounded, the far
 * end a straight cut from `far[0]` (at z −0.177) to `far[1]` (at z 0.177 or,
 * on Highlight_06, 0.171). */
const bar = (far: readonly [V2, V2]): V2[] => [
  [-1.917, -0.092], [-1.906, -0.135], [-1.875, -0.165], [-1.832, -0.177], far[0], far[1],
  [-1.832, 0.177], [-1.875, 0.165], [-1.906, 0.135], [-1.917, 0.092],
];

/** The ring round each icon [data]: trace.py's outer loop, a 28-gon of
 * radius 0.275, and its first hole, 0.243 round to 0.001. */
const ICON_RING: Part = { kind: "ring", r0: 0.243, r1: 0.275, h: 0.025 };

/** The icons' square edge [data]: their meshes have only two heights, 0
 * and 0.025, the walls straight between. */
const SQUARE: V2[] = [[0, 0], [0, 0.025]];

/** The person icon's body [data]: trace.py's loop, a triangle, the same in
 * Icon_03 and Shape11. */
const PERSON_BODY: V2[] = [[-0.041, 0.19], [0.129, -0.049], [-0.086, -0.049]];

/** The footer's two cups [data]: a bowl 0.2 round sunk from the top face to
 * 0.042 at its centre, as (radius, height) down from the rim (the vertices
 * within 0.3 of each centre, by distance from the centre; the left and right
 * agree to 0.001). Rim first, so the inside faces up. */
const CUP: V2[] = [[0.2, 0.22], [0.2, 0.2], [0.185, 0.167], [0.17, 0.132], [0.145, 0.101], [0.115, 0.076], [0.075, 0.057], [0.04, 0.045], [0, 0.042]];

/** The grills' core and rib radii [data]: the ring radii about each
 * station's centre, 0.0717 and 0.1217 to 0.0001, 19 vertices round. */
const GRILL_R: V2 = [0.0717, 0.1217];

export const LIVE_PARTS: Record<string, Part> = {
  // The panel's flat pieces: the outlines [data] are trace.py's (tol 0.02,
  // the bottom face's loop) unless said; lo and hi the mesh's y range.
  mainpanel: {
    kind: "plate", axes: "xz", lo: 0, hi: 0.1, edge: EDGE_PANEL,
    outline: [[4.313, 1.398], [4.319, 1.449], [4.068, 1.256], [3.679, 1.136], [3.192, 1.077], [2.645, 1.066], [1.53, 1.14], [-0.617, 1.377], [-2.223, 1.492], [-3.016, 1.475], [-3.422, 1.348], [-3.604, 1.236], [-3.572, 0.603], [-3.609, 0.028], [-3.905, -1.829], [-3.953, -2.701], [3.622, -2.684], [3.622, -3.349], [4.031, -3.253], [4.187, -3.16], [4.374, -2.926], [4.442, -2.766], [4.477, -2.501], [4.257, -1.3], [4.175, -0.516], [4.187, 0.314]],
  },
  Line06: {
    kind: "plate", axes: "xz", lo: 0, hi: 0.1, edge: EDGE_PANEL,
    outline: [[2.891, -2.578], [4.654, -2.424], [4.575, -1.262], [4.558, -0.474], [4.597, -0.024], [4.785, 1.046], [4.781, 1.266], [4.726, 1.439], [4.634, 1.571], [4.518, 1.664], [4.392, 1.724], [4.164, 1.756], [3.561, 1.636], [2.8, 1.399], [1.501, 0.929], [-1.258, 1.474], [-2.617, 1.664], [-2.886, 1.649], [-3.119, 1.588], [-3.315, 1.491], [-3.473, 1.366], [-3.59, 1.225], [-3.697, 0.928], [-3.573, -0.598], [-3.571, -1.702], [-3.352, -2.223], [-2.692, -2.552], [-1.664, -2.719], [-0.342, -2.758], [1.201, -2.7]],
  },
  // The LiveChrome strip. Its edge [data] is the panel's 0.03 higher: wall to
  // 0.06, then (0.02, 0.1) and (0.05, 0.13). Its UVs [data] are linear in x
  // and z to 0.0001 (mesh.py, a least-squares fit over every vertex).
  Line07: {
    kind: "plate", axes: "xz", lo: 0, hi: 0.13, edge: [[0, 0], [0, 0.06], [0.02, 0.1], [0.05, 0.13]],
    uv: { u: [[-1.318, 0.0004], [2.753, 0.9995]], v: [0.27093, 0.21431] },
    outline: [[1.499, -1.013], [2.753, -0.465], [1.249, 1.44], [0.571, 2.248], [-0.017, 2.882], [-0.485, 3.285], [-0.805, 3.4], [-0.946, 3.167], [-1.066, 2.135], [-1.301, 0.579], [-1.316, 0.087], [-1.289, -0.138], [-1.234, -0.344], [-1.145, -0.53], [-1.03, -0.696], [-0.703, -0.973], [-0.3, -1.165], [-0.075, -1.224], [0.394, -1.262], [0.803, -1.225], [1.163, -1.136]],
  },
  // The grey frame behind the panel: a floor 0.04 thick with a raised lip
  // all round. The lip [data] is one profile swept round the 92-point
  // outline: every one of the mesh's 18 heights has 92 vertices, each height
  // at one inset from the bottom loop to 0.002. Up the wall to 0.107, over the
  // crest (0.14 at 0.04 in), down the inner slope to the floor at 0.24 in.
  Line05: {
    kind: "plate", axes: "xz", lo: 0, hi: 0.14,
    edge: [[0, 0], [0, 0.107], [0.004, 0.121], [0.011, 0.132], [0.023, 0.1385], [0.04, 0.14], [0.063, 0.1355], [0.094, 0.124], [0.133, 0.105], [0.181, 0.077], [0.24, 0.04]],
    outline: [[-5.208, -1.142], [-5.17, 0.302], [-5.195, 0.878], [-5.257, 1.296], [-5.255, 1.616], [-5.157, 1.868], [-5.066, 1.973], [-4.696, 2.207], [-4.222, 2.299], [-3.256, 2.292], [-1.445, 2.075], [-0.515, 1.998], [0.066, 1.993], [0.707, 2.092], [1.773, 2.352], [2.421, 2.42], [2.621, 2.4], [2.782, 2.342], [2.904, 2.252], [3.043, 2.013], [3.058, 1.752], [2.871, 0.594], [2.841, 0.004], [2.902, -0.939], [3.133, -2.14], [3.148, -2.439], [3.091, -2.684], [2.967, -2.948], [2.767, -3.153], [2.633, -3.22], [2.301, -3.307], [1.698, -3.331], [1.112, -3.265], [0.498, -3.139]],
  },
  // The panel's top and bottom pieces, their edges rounded over. The
  // outlines [data] are the loop at height 0.045, where the edge is widest
  // (level.py, tol 0.02).
  top_panel: {
    kind: "plate", axes: "xz", lo: 0, hi: 0.22, edge: EDGE_FALLOFF,
    outline: [[-4.546, -0.019], [-4.414, -0.416], [-4.342, -0.543], [-4.134, -0.771], [-3.843, -0.953], [-3.66, -1.02], [-3.46, -1.073], [-2.988, -1.115], [-2.304, -1.03], [-1.006, -0.549], [-0.556, -0.447], [-0.291, -0.42], [0.613, -0.431], [2.447, -0.618], [2.946, -0.591], [3.338, -0.456], [3.48, -0.331], [3.596, -0.189], [3.666, -0.038], [3.721, 0.221], [3.713, 0.319], [3.629, 0.452], [3.493, 0.521], [3.336, 0.547], [0.713, 0.531], [0.489, 0.485], [0.243, 0.327], [-0.009, 0.279], [-4.553, 0.252]],
  },
  // The footer holds the two button pods in cups [data]: the cups' centres
  // are the small loops at height 0.045 (level.py). Its UVs [data] are linear
  // in x and z to 0.0001.
  footer: {
    kind: "group",
    uv: { u: [[-3.854, 0.0005], [4.172, 0.9995]], v: [0.56094, 0.92146] },
    parts: [
      {
        kind: "plate", axes: "xz", lo: 0, hi: 0.22, edge: EDGE_FALLOFF, holes: [[-2.798, 0.057, 0.2], [3.418, -0.044, 0.2]],
        outline: [[-3.828, -0.503], [-3.783, -0.509], [-3.523, -0.359], [-3.291, -0.283], [-2.76, -0.255], [-1.274, -0.325], [1.646, -0.585], [2.896, -0.592], [3.475, -0.536], [3.856, -0.436], [4.016, -0.344], [4.104, -0.252], [4.158, -0.138], [4.171, -0.001], [4.126, 0.196], [4.021, 0.353], [3.84, 0.439], [3.657, 0.47], [3.157, 0.454], [1.798, 0.169], [1.119, 0.11], [0.407, 0.136], [-1.667, 0.349], [-2.807, 0.398], [-3.267, 0.322], [-3.488, 0.224], [-3.649, 0.109], [-3.757, -0.007], [-3.846, -0.175]],
      },
      { kind: "lathe", sides: 32, centre: [-2.798, 0.057], profile: CUP },
      { kind: "lathe", sides: 32, centre: [3.418, -0.044], profile: CUP },
    ],
  },
  // The header: a quarter round [data] about the line y = 0, z = 0.396 (its
  // flat wall), its radius changing along x. Every vertex lies on the circle
  // of its column to 0.001 (header.py: the mesh has 40 columns of 24
  // vertices, 4.1° apart round the quarter); the radii are the columns'
  // (x, radius), the two end columns' few-thousandths wiggle set to 0. The
  // UVs [data] are planar in x and z to 0.0001 (y plays no part).
  header: {
    kind: "sweep", z: 0.396, segments: 22,
    uv: { u: [[-4.014, 0.0005], [3.823, 0.9995]], v: [0.61056, 0.95187] },
    radii: [[-4.014, 0], [-4.002, 0.132], [-3.982, 0.255], [-3.949, 0.377], [-3.894, 0.496], [-3.811, 0.611], [-3.693, 0.722], [-3.533, 0.827], [-3.337, 0.918], [-3.117, 0.986], [-2.875, 1.027], [-2.614, 1.037], [-2.336, 1.015], [-2.043, 0.957], [-1.736, 0.859], [-1.447, 0.746], [-1.198, 0.643], [-0.977, 0.552], [-0.775, 0.475], [-0.581, 0.413], [-0.385, 0.368], [-0.176, 0.342], [0.066, 0.329], [0.345, 0.325], [0.655, 0.33], [0.984, 0.345], [1.325, 0.37], [1.667, 0.407], [2.003, 0.455], [2.324, 0.499], [2.628, 0.521], [2.908, 0.52], [3.156, 0.496], [3.367, 0.45], [3.533, 0.381], [3.649, 0.289], [3.724, 0.198], [3.774, 0.129], [3.805, 0.079], [3.823, 0]],
  },

  // The menu bars (Highlight_05 the highlight, 06 to 08 the buttons). Their
  // UVs [data]: u runs 0 to 1 from the pod end to the far end, v = 0.5 +
  // 2.83 z across (a least-squares line in x and in z; worst 0.005, but 0.03
  // on Highlight_06, whose slanted far end puts some z in u).
  Highlight_05: {
    kind: "plate", axes: "xz", lo: 0, hi: 0.187, edge: EDGE_BAR, outline: bar([[1.397, -0.177], [1.361, 0.177]]),
    uv: { u: [[-1.917, 0.0004], [1.397, 1.0047]], v: [0.49886, 2.81722] },
  },
  Highlight_06: {
    kind: "plate", axes: "xz", lo: 0, hi: 0.187, edge: EDGE_BAR, outline: bar([[1.615, -0.177], [1.422, 0.171]]),
    uv: { u: [[-1.917, 0.0003], [1.615, 1.0293]], v: [0.50091, 2.83058] },
  },
  Highlight_07: {
    kind: "plate", axes: "xz", lo: 0, hi: 0.187, edge: EDGE_BAR, outline: bar([[1.359, -0.177], [1.368, 0.177]]),
    uv: { u: [[-1.917, 0.0005], [1.368, 0.9995]], v: [0.5, 2.82639] },
  },
  Highlight_08: {
    kind: "plate", axes: "xz", lo: 0, hi: 0.187, edge: EDGE_BAR, outline: bar([[1.374, -0.177], [1.412, 0.177]]),
    uv: { u: [[-1.917, 0.0004], [1.412, 1.0043]], v: [0.5006, 2.82305] },
  },

  // The message picture: a two-sided card with no thickness [data] (12
  // triangles, all at y 0); its corners' UVs [data] mirror x (u 1 at x
  // −2.647, 0 at 1.328) and run v 0 to 1 from z 0.148 to −3.75.
  gamepic: {
    kind: "plate", axes: "xz", lo: 0, hi: 0, edge: [[0, 0], [0, 0]],
    outline: [[-2.647, 0.148], [-2.641, -3.75], [1.328, -3.746], [1.325, 0.148]],
    uv: { u: [[-2.647, 1], [1.328, 0]], v: [0.03807, -0.25652] },
  },

  // The friend icons, 0.025 thick [data]. Icon_01 (invitations) is the ring
  // with an envelope in it, its body and flap two islands (trace.py's loops
  // 3 and 4, tol 0.003); the top face's area, 0.1200, is the three pieces'
  // 0.1212 to 1%. Icon_03 (friend requests) is the ring with a person: the
  // body triangle and a round head (0.054 round, at 0.026, −0.122).
  Icon_01: {
    kind: "group",
    parts: [
      ICON_RING,
      { kind: "plate", axes: "xz", lo: 0, hi: 0.025, edge: SQUARE, outline: [[-0.156, -0.085], [-0.155, 0.144], [0.148, 0.144], [0.149, -0.08], [-0.003, 0.069]] },
      { kind: "plate", axes: "xz", lo: 0, hi: 0.025, edge: SQUARE, outline: [[-0.156, -0.122], [-0.002, 0.032], [0.148, -0.122]] },
    ],
  },
  Icon_03: {
    kind: "group",
    parts: [
      ICON_RING,
      { kind: "plate", axes: "xz", lo: 0, hi: 0.025, edge: SQUARE, outline: PERSON_BODY },
      { kind: "lathe", sides: 28, centre: [0.026, -0.122], profile: [[0, 0], [0.054, 0], [0.054, 0.025], [0, 0.025]] },
    ],
  },
  // The friends-online person, without a ring: Shape10 its head [data] (a
  // 28-gon, x −0.0281 to 0.0795, z −0.1757 to −0.0681), Shape11 its body.
  Shape10: { kind: "lathe", sides: 28, centre: [0.0257, -0.1219], profile: [[0, 0], [0.0538, 0], [0.0538, 0.025], [0, 0.025]] },
  Shape11: { kind: "plate", axes: "xz", lo: 0, hi: 0.025, edge: SQUARE, outline: PERSON_BODY },

  // The button pods [data]: spheres (a least-squares fit to the 482
  // vertices, each within 0.004 of it); 01 and 02 are the same mesh.
  S_Lang_select_pod_inner01: { kind: "ball", at: [-4.487, 27.745, -7.727], r: 0.9565 },
  S_Lang_select_pod_inner02: { kind: "ball", at: [-4.487, 27.745, -7.727], r: 0.9565 },
  S_Lang_select_pod_outer01: { kind: "ball", at: [-4.487, 27.745, -7.727], r: 1.0485 },
  S_Lang_select_pod_outer02: { kind: "ball", at: [-4.487, 27.745, -7.727], r: 1.0485 },

  // The glowing rod at the panel's left [data]: a cylinder 0.015 round, y 0
  // to 6.141, 18 sides.
  Cylinder02: { kind: "lathe", sides: 18, profile: [[0, 0], [0.015, 0], [0.015, 6.141], [0, 6.141]] },

  // The grills above and below the panel: ribbed tubes [data]. 68 stations
  // evenly spaced along a bend in the x, y plane (0.0577 apart on top_grill,
  // 0.0571 on lower_grill, each spacing within 0.0003); the spans between
  // them alternately core and rib, a core first and last, so 33 teeth. The
  // centreline is 7 of the stations' centres; the curve through them passes
  // within 0.0035 of every station's centre (0.0016 on lower_grill).
  top_grill: {
    kind: "ribs", n: 68, r: GRILL_R, sides: 19,
    points: [[0.0426, -0.0123, 0], [0.0026, 0.6203, 0], [0.0108, 1.2542, 0], [0.0745, 1.9427, 0], [0.1828, 2.5673, 0], [0.3381, 3.1821, 0], [0.5396, 3.7829, 0]],
  },
  lower_grill: {
    kind: "ribs", n: 68, r: GRILL_R, sides: 19,
    points: [[0.0094, -0.0036, 0], [0, 0.624, 0], [0.0123, 1.2515, 0], [0.0502, 1.9352, 0], [0.1075, 2.5603, 0], [0.1862, 3.1829, 0], [0.2863, 3.8028, 0]],
  },

  // The wires [data]: the centres of the tubes' 16-vertex rings (each vertex
  // less its radius along its normal, clustered), in order, simplified to
  // within 0.02. tube_01 is 0.118 round (64 rings, 0.117 to 0.119); tube_02
  // 0.06 (0.059 to 0.061), its start bent through a right angle into +z.
  tube_01: {
    kind: "tube", radius: 0.118,
    points: [[-11.523, 1.165, 2.461], [-10.306, 2.494, 2.278], [-9.566, 3.216, 2.277], [-9.066, 3.641, 2.357], [-8.814, 3.833, 2.427], [-8.303, 4.167, 2.637], [-8.044, 4.306, 2.782], [-7.519, 4.521, 3.162], [-7.252, 4.595, 3.401], [-6.71, 4.667, 3.987], [-6.434, 4.662, 4.339], [-5.906, 4.57, 5.093], [-5.681, 4.489, 5.411], [-5.291, 4.262, 5.936], [-4.968, 3.958, 6.334], [-4.697, 3.588, 6.634], [-4.462, 3.163, 6.864], [-3.716, 1.412, 7.519], [-3.461, 0.882, 7.778], [-3.159, 0.36, 8.12], [-3.05, 0.111, 8.249], [-2.963, -0.129, 8.333], [-2.896, -0.361, 8.376], [-2.849, -0.584, 8.379], [-2.82, -0.8, 8.345], [-2.808, -1.008, 8.275], [-2.832, -1.404, 8.041], [-2.911, -1.776, 7.692], [-3.039, -2.129, 7.247], [-3.205, -2.465, 6.723], [-3.401, -2.788, 6.137], [-3.968, -3.564, 4.52]],
  },
  tube_02: {
    kind: "tube", radius: 0.06,
    points: [[-7.38, 1.04, 1.545], [-7.38, 1.047, 1.487], [-7.375, 1.03, 1.42], [-7.374, 0.947, 1.384], [-7.378, 0.801, 1.428], [-7.414, 0.346, 1.724], [-7.565, -0.629, 2.572], [-7.754, -1.381, 3.318], [-7.882, -1.765, 3.721], [-8.212, -2.508, 4.55], [-8.419, -2.852, 4.96], [-8.657, -3.167, 5.357], [-8.927, -3.445, 5.732], [-9.232, -3.678, 6.079], [-9.574, -3.859, 6.39], [-9.955, -3.98, 6.655], [-10.378, -4.033, 6.869], [-10.841, -4.009, 7.023], [-11.085, -3.959, 7.21], [-11.296, -3.887, 7.429], [-11.476, -3.793, 7.673], [-11.755, -3.549, 8.218], [-11.86, -3.399, 8.51], [-12.012, -3.053, 9.103], [-12.106, -2.651, 9.676], [-12.137, -2.433, 9.943], [-12.183, -1.965, 10.411], [-12.203, -1.719, 10.6], [-12.223, -1.466, 10.755], [-12.246, -1.207, 10.868], [-12.278, -0.943, 10.938], [-12.319, -0.677, 10.954], [-12.37, -0.408, 10.914], [-12.437, -0.138, 10.815], [-12.522, 0.131, 10.646], [-12.641, 0.476, 10.367], [-12.83, 1.047, 9.79], [-12.962, 1.471, 9.188], [-13.042, 1.766, 8.565], [-13.064, 1.869, 8.246], [-13.079, 1.999, 7.595], [-13.073, 2.03, 7.264], [-13.036, 2.032, 6.592], [-12.935, 1.918, 5.565], [-12.697, 1.552, 3.824]],
  },
};
