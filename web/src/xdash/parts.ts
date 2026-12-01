// The main menu's parts (docs/live/web/xdash/engine.md, "The parts"): every shape
// the scene places, built here. Each is one of a few kinds: a flat plate (an
// outline, its holes and its thickness, edges rounded), a lathe (a profile
// turned round an axis), a tube (a centreline and a radius), a sphere band
// hollowed by a cylinder, or a disc; for the Live Today screen also a ribbed
// tube, a quarter round swept along x, and a group of parts made as one, and
// a plate's edge can follow a measured profile. The outlines, profiles and centrelines
// are measured sizes of the retail parts (THIRD_PARTIES.md), a few points
// each; the surfaces are this project's.

import * as THREE from "three";
import { ACCOUNTS_PARTS } from "./accountsParts";
import { CD_PLAYER_PARTS } from "./cdPlayerParts";
import { mergeGeometries } from "three/addons/utils/BufferGeometryUtils.js";
import { FILES_PARTS } from "./filesParts";
import { KEYBOARD_PARTS } from "./keyboardParts";
import { MESSAGE_PARTS } from "./messageParts";
import { LIVE_PARTS } from "./liveParts";
import { POD_PARTS } from "./podParts";
import { SETTINGS_PARTS } from "./settingsParts";

type V2 = readonly [number, number];
type V3 = readonly [number, number, number];

/** A flat plate: an outline and round holes in the plane of two axes, and
 * its thickness along the third, from `lo` to `hi`. */
interface Plate {
  kind: "plate";
  /** The plane the outline's points lie in (x, z); the thickness runs along y. */
  axes: "xz";
  outline: V2[];
  holes?: (readonly [number, number, number])[];
  /** Holes of any shape, each a polygon in the outline's plane. */
  polyHoles?: (readonly V2[])[];
  lo: number;
  hi: number;
  /** A smooth outline (a spline through the points) rather than straight sides. */
  smooth?: boolean;
  /** Texture coordinates as the retail mesh has them: u a piecewise line
   * through (x, u) knots, v = a + b * z. Without it the plate keeps three's. */
  uv?: { u: readonly V2[]; v: V2 };
  /** A lean of the whole plate: y rises this much per unit of x and of z,
   * so `lo` and `hi` are its faces at x = z = 0. */
  lean?: V2;
  /** The edge's measured profile in place of the default rounding: (inset,
   * height above `lo`) points from the `lo` face round to the `hi` face, the
   * outline moved inward by each inset. The faces close the first and the
   * last point; the holes are straight walls between them. */
  edge?: readonly V2[];
}

/** A lathe: (radius, height) points turned round the y axis, `sides` round. */
interface Lathe {
  kind: "lathe";
  profile: V2[];
  sides: number;
  /** Turn the result so the axis runs along z, centred here (x, y). */
  zAxisAt?: V2;
  /** The axis the profile turns round (y unless set), its heights along it. */
  axis?: "x" | "y" | "z";
  /** Where the axis sits in the other two axes (in x, y, z order). */
  centre?: V2;
}

/** A ball of radius `r` centred at `at`. */
interface Ball {
  kind: "ball";
  at: V3;
  r: number;
}

/** A flat ring in the x, z plane, `h` thick along y. */
interface Ring {
  kind: "ring";
  r0: number;
  r1: number;
  h: number;
}

/** A flat rectangle in the x, z plane facing +y, its texture across it. */
interface Quad {
  kind: "quad";
  w: number;
  h: number;
}

/** A tube of this radius along a smooth curve through the points. */
interface Tube {
  kind: "tube";
  points: V3[];
  radius: number;
}

/** A band of a sphere of radius `r`, `lat` degrees each side of its equator
 * and from `az` to `az2` degrees round its axis, hollowed by the cylinder
 * its edges meet. */
interface Shell {
  kind: "shell";
  r: number;
  lat: number;
  az: V2;
}

interface Disc {
  kind: "disc";
  r: number;
}

/** A loft: rings of the same number of points, bottom to top, joined
 * point to point into a closed band, and capped at the first and the last
 * by the triangles of the flat outline `flat` (its points one for one with
 * the rings'), so a bent shape keeps the caps of its flat one. */
interface Loft {
  kind: "loft";
  flat: V2[];
  rings: V3[][];
}

/** A ribbed tube: `n` stations evenly spaced along a smooth curve through
 * the points, the spans between them alternately `r[0]` (the core, first
 * and last) and `r[1]` (a rib), `sides` round, its ends closed. */
interface Ribs {
  kind: "ribs";
  points: V3[];
  n: number;
  r: V2;
  sides: number;
}

/** A quarter round along x: at each (x, r) knot a quarter circle of radius
 * r about the line y = 0, z = `z`, from (y 0, z − r) up to (y r, z), with the
 * flat wall at z = `z` closing it; `segments` round the quarter. */
interface Sweep {
  kind: "sweep";
  z: number;
  radii: V2[];
  segments: number;
  /** Texture coordinates as `Plate["uv"]`: planar in x and z. */
  uv?: { u: readonly V2[]; v: V2 };
}

/** Several parts made as one, for a retail mesh that is more than one shape
 * (a ring with an icon inside it, a plate with cups in it). */
interface Group {
  kind: "group";
  parts: Part[];
  /** Texture coordinates over the whole group, as `Plate["uv"]`. */
  uv?: { u: readonly V2[]; v: V2 };
}

export type Part = Plate | Lathe | Tube | Shell | Disc | Ball | Ring | Quad | Loft | Ribs | Sweep | Group;

/** The main menu bars' UVs (mainmenu5.xip games_metapanel, measured with
 * mesh.py): u runs 0.0266 a unit from the pod end to x -13.26 and from
 * -43.63 to the far end, and stretches between; v is linear in z. */
const BAR_UV = {
  u: [[3.142, 0.0098], [-13.26, 0.4463], [-43.63, 0.9584], [-44.71, 0.9871]],
  v: [1.3616, 0.149107],
} as const satisfies Plate["uv"];

/** The main menu bars' lean (see `games_metapanel`). */
const BAR_LEAN: V2 = [0.00731, -0.0016];

/** A main menu bar's outline (mainmenu5.xip `games_metapanel`,
 * `music_metapanel`, `settings_text_metapanel`, the ring of the mesh's
 * widest edge, measured with mesh.py): the pod end's tabs, the long side,
 * and the far end with its corner cut at about 45° (from x -43.63 to
 * -44.71, z -8.238 to -7.215), which the scene's turn puts at the top
 * right. The three meshes differ only in the far end's other corner, `farZ`. */
const bar = (farZ: number): V2[] => [
  [-44.68, farZ], [-3.295, -3.352], [-2.083, -3.344], [-1.384, -2.585], [2.448, -2.59], [3.142, -3.376], [3.142, -7.833],
  [2.711, -8.35], [-7.256, -8.354], [-8.031, -8.979], [-12.43, -8.987], [-13.26, -8.179], [-43.63, -8.238], [-44.71, -7.215],
];

export const PARTS: Record<string, Part> = {
  // The orb's pod.
  shell09: { kind: "shell", r: 27.4, lat: 39.5, az: [191, 270] },
  shell10: { kind: "shell", r: 26.85, lat: 28.5, az: [122.6, 270] },
  shell11: { kind: "shell", r: 28.3, lat: 44.8, az: [240, 270] },
  socketOuter: {
    kind: "lathe", sides: 20,
    profile: [[0, -2.81], [16.54, -2.81], [15.83, -0.66], [12.58, 3.39], [11.13, 5.08], [11.13, 6.78], [11.91, 8.41], [11.91, 10.22], [11.13, 11.86], [11.13, 13.55], [12.47, 15.24], [12.58, 16.94], [0, 16.94]],
  },
  socketInner: {
    kind: "lathe", sides: 20,
    profile: [[0, -0.41], [13.09, -0.41], [12.38, 0.57], [9.13, 4.42], [7.68, 5.08], [7.68, 6.78], [8.46, 8.41], [8.46, 10.22], [7.68, 11.86], [7.68, 13.55], [9.02, 15.24], [9.13, 16.94], [0, 16.94]],
  },
  claw: {
    kind: "plate", axes: "xz", lo: -13, hi: 0, smooth: true,
    outline: [[-3.7, 19.5], [4.7, 20.1], [13.1, 20.1], [14.2, 18.3], [14.2, 2.7], [9.3, -1.1], [4, -5.7], [0.9, -12.6], [-0.6, -23.3], [-0.1, -30.6], [-3.2, -24.8], [-7.5, -15.6], [-10.1, -4.9], [-10.2, 2.7], [-9, 10.3], [-6.7, 16.1]],
    holes: [[0.5, 9.7, 2.75], [-3.5, 0.7, 1.83]],
  },
  disc: { kind: "disc", r: 28 },

  // The large X behind the menu, and its ring.
  linkPlate: {
    kind: "plate", axes: "xz", lo: -2.51, hi: 0,
    outline: [[3.57, -4.43], [6.7, -3.9], [6.11, 1.13], [5.52, 1.61], [1.97, 3.2], [-1.22, 3.79], [-4.12, 3.56], [-6.07, 2.49], [-6.19, 1.49], [-5.48, 0.42], [-2.52, 0.6], [-0.69, -0.05], [1.38, -1.53]],
    holes: [[3.87, -1.1, 1.12], [-0.21, 1.72, 0.9], [-4.82, 1.63, 0.59]],
  },
  linkPlateMirror: {
    kind: "plate", axes: "xz", lo: 0, hi: 2.51,
    outline: [[1.4, -3.81], [3.35, -3.75], [5.72, -2.8], [6.19, -2.33], [6.25, -1.68], [5.66, -0.55], [4.95, -0.32], [2.58, -0.61], [0.16, 0.33], [-1.26, 1.4], [-3.57, 4.47], [-6.7, 3.88], [-6.11, -1.09], [-5.76, -1.44], [-2.15, -3.16]],
    holes: [[0.15, -1.79, 0.9], [4.76, -1.69, 0.59], [-3.93, 1.04, 1.12]],
  },
  ring: {
    kind: "plate", axes: "xz", lo: -2.49, hi: 0, smooth: true,
    outline: Array.from({ length: 24 }, (_, i) => [10.59 + 11.85 * Math.cos((i / 24) * 2 * Math.PI), -12.62 + 11.85 * Math.sin((i / 24) * 2 * Math.PI)] as const),
    holes: [[10.59, -12.62, 10.11]],
  },

  // A menu item.
  pin: { kind: "lathe", sides: 16, profile: [[0, 0], [0.3, 0], [0.41, 0.1], [0.41, 2.6], [0.3, 2.7], [0, 2.7]] },
  armPin: { kind: "lathe", sides: 16, profile: [[0, 0], [0.32, 0], [0.42, 0.15], [0.42, 1.9], [0.32, 2.05], [0, 2.05]] },
  crescent: {
    kind: "plate", axes: "xz", lo: 0, hi: 1.95, smooth: true,
    outline: [[-0.82, -5.95], [-0.56, -5.54], [-0.87, -4.25], [-0.87, -3.06], [0.37, 0.19], [-0.41, 0.76], [-1.08, 2.1], [-1.13, 2.98], [-0.67, 4.37], [-0.67, 4.99], [-0.92, 5.3], [-1.59, 5.35], [-2.16, 5.04], [-3.09, 2.77], [-3.35, 1.02], [-3.35, -1], [-3.04, -2.75], [-2.47, -4.09], [-1.7, -5.28]],
  },
  podSupport: {
    kind: "plate", axes: "xz", lo: 0, hi: 2.5,
    outline: [[-1.55, -2.55], [0.3, -2.5], [2.47, -2.02], [4.16, -1.33], [5.81, -0.27], [3.95, -0.65], [1.78, -0.49], [-0.07, 0.41], [-1.29, 1.74], [-1.98, 3.11], [-5.74, 3.17], [-5.79, 0.15], [-5.53, -0.86], [-3.67, -2.02]],
    holes: [[-1.24, -1.02, 0.59], [-3.44, -0.1, 0.83]],
  },
  nozzle: { kind: "lathe", sides: 18, profile: [[0, -5.79], [1.04, 3.07], [1.93, 4.15], [1.93, 9.05], [1.5, 9.22], [1.5, 11.52], [0, 11.52]] },
  dial: { kind: "lathe", sides: 8, profile: [[0, 0], [2.07, 0], [2.07, 1.76], [3.18, 2.8], [3.18, 5.97], [2.07, 7.04], [0, 7.04]] },
  panelSupport: {
    kind: "plate", axes: "xz", lo: -1.01, hi: -0.15,
    outline: [[1.79, -11.45], [2.32, -11.45], [2.45, -11.27], [2.41, -5.89], [3.06, -5.19], [3.06, -3.14], [1.75, -1.87], [0.13, -1.87], [-0.96, -2.96], [1.05, -2.92], [1.62, -3.44], [1.66, -11.19]],
    holes: [[2.14, -3.16, 0.16], [1.52, -2.57, 0.15]],
  },
  // The bars. The retail meshes are 0.75 thick, their faces a plane leaning
  // 0.0073 a unit along x (back face y = 0.0371 + 0.00731 x − 0.0016 z, a
  // least-squares fit to the 14 back-face vertices, worst 0.05; mesh.py).
  games_metapanel: { kind: "plate", axes: "xz", lo: 0.0371, hi: 0.7871, lean: BAR_LEAN, uv: BAR_UV, outline: bar(-3.409) },
  music_metapanel: { kind: "plate", axes: "xz", lo: 0.0371, hi: 0.7871, lean: BAR_LEAN, uv: BAR_UV, outline: bar(-3.478) },
  settings_text_metapanel: { kind: "plate", axes: "xz", lo: 0.0371, hi: 0.7871, lean: BAR_LEAN, uv: BAR_UV, outline: bar(-3.409) },
  // The wires from each pod to its bar.
  games_tube: { kind: "tube", radius: 0.017, points: [[-0.2, 0.04, -4.16], [-0.2, -0.27, -4.19], [-0.18, -0.55, -4.25], [-0.11, -0.92, -4.48], [-0.17, -1.12, -4.69], [-0.43, -1.41, -4.91], [-0.52, -1.59, -5.06], [-0.48, -1.78, -5.29], [-0.3, -2.02, -5.61], [-0.19, -2.34, -5.91], [-0.25, -2.6, -6.08], [-0.44, -3, -6.27], [-0.76, -3.45, -6.54], [-1.1, -3.6, -6.69], [-1.55, -3.65, -6.79], [-2.03, -3.66, -6.85]] },
  games_tube_0: { kind: "tube", radius: 0.016, points: [[-0.66, 0.05, -3.73], [-0.72, -0.27, -3.76], [-0.83, -0.23, -3.83], [-1.15, 0.44, -4.07], [-1.35, 0.89, -4.31], [-1.41, 0.9, -4.5], [-1.39, 0.66, -4.64], [-1.27, -0.03, -4.82], [-0.99, -1.49, -5.06], [-0.9, -1.99, -5.24], [-1.04, -1.52, -5.34], [-1.27, -0.99, -5.37], [-1.4, -0.95, -5.39], [-1.51, -1.32, -5.4], [-1.56, -1.7, -5.31], [-1.55, -1.8, -5.14], [-1.58, -1.77, -4.91], [-1.71, -1.78, -4.84], [-1.91, -1.92, -4.93], [-2.23, -2.32, -5.49], [-2.47, -2.54, -5.97], [-2.63, -2.43, -6.07], [-2.75, -1.9, -5.68]] },
  music_tube: { kind: "tube", radius: 0.025, points: [[-0.68, -0.06, -3.77], [-0.77, -0.28, -3.81], [-1, 0.09, -3.96], [-1.25, 0.68, -4.18], [-1.4, 0.94, -4.45], [-1.34, 0.34, -4.74], [-1.03, -1.24, -5.02], [-0.9, -1.85, -5.2], [-0.95, -1.57, -5.31], [-1.21, -0.61, -5.37], [-1.4, -0.35, -5.39], [-1.53, -0.79, -5.4], [-1.57, -1.2, -5.31], [-1.56, -1.6, -4.99], [-1.68, -1.76, -4.84], [-2.01, -2.02, -5.06], [-2.43, -2.48, -5.89], [-2.61, -2.48, -6.14], [-2.75, -2.17, -6.02], [-2.81, -1.85, -5.76]] },
  music_tube_0: { kind: "tube", radius: 0.025, points: [[-0.2, -0.03, -4.17], [-0.2, -0.38, -4.21], [-0.16, -0.68, -4.31], [-0.12, -1.03, -4.61], [-0.48, -1.48, -4.96], [-0.55, -1.69, -5.21], [-0.39, -2.08, -5.8], [-0.35, -2.34, -6.09], [-0.47, -2.71, -6.32], [-0.97, -3.46, -6.73], [-1.4, -3.63, -6.88], [-2.11, -3.65, -6.94]] },
  settings_tube: { kind: "tube", radius: 0.025, points: [[-0.2, -0.03, -4.17], [-0.2, -0.38, -4.22], [-0.13, -0.79, -4.47], [-0.17, -1.12, -4.89], [-0.48, -1.49, -5.18], [-0.57, -1.8, -5.43], [-0.43, -2.69, -6.2], [-0.47, -3.1, -6.46], [-0.77, -3.65, -6.73], [-1.09, -3.87, -6.84], [-1.35, -3.87, -6.87], [-2.18, -3.66, -6.87]] },
  settings_tube_0: { kind: "tube", radius: 0.025, points: [[-0.68, -0.06, -3.84], [-0.77, -0.28, -3.88], [-1, 0.09, -4.02], [-1.25, 0.68, -4.22], [-1.4, 0.94, -4.46], [-1.34, 0.34, -4.74], [-1.03, -1.24, -5.03], [-0.9, -1.85, -5.27], [-0.95, -1.57, -5.45], [-1.21, -0.61, -5.65], [-1.4, -0.35, -5.72], [-1.53, -0.79, -5.74], [-1.57, -1.2, -5.65], [-1.56, -1.6, -5.35], [-1.68, -1.76, -5.21], [-2.01, -2.02, -5.39], [-2.47, -2.49, -6], [-2.67, -2.5, -6.12], [-2.82, -2.19, -5.93], [-2.87, -1.88, -5.66]] },

  // The select probe and its long tube.
  probe: { kind: "lathe", sides: 16, zAxisAt: [56.26, -9.35], profile: [[0, -7.4], [1.38, -6.99], [1.37, -5.78], [0.83, -5.18], [0.83, -4.46], [1.66, -3.78], [1.66, 1.77], [1.13, 2.54], [0.25, 5.95], [0, 7.01]] },
  probeArm: {
    kind: "plate", axes: "xz", lo: -9.35, hi: -8.81,
    outline: [[54.99, -2.83], [57.24, -2.03], [57.22, 0.42], [56.63, 0], [56.33, -1], [55.21, -1.8], [54.27, -1.3], [54.02, 3.2], [53.69, 0.89], [53.57, -1.55]],
  },
  Main_select_tube: { kind: "tube", radius: 0.8, points: [[-53.04, 0.35, -46.17], [-45.05, -0.22, -49.82], [-39.54, -0.25, -51.55], [-26.91, 0.81, -53], [-19.3, 2.26, -52.59], [-11.31, 4.38, -51.29], [-3.68, 6.8, -48.9], [3.56, 9.22, -45.18], [10.36, 11.33, -39.93], [16.69, 12.82, -32.9], [22.52, 13.39, -23.88], [27.25, 12.64, -13.76], [30.36, 10.68, -3.41], [31.88, 7.99, 7.47], [31.87, 5.01, 19.15], [30.37, 2.19, 31.92], [27.44, 0, 46.06], [23.14, -1.92, 59.75], [17.69, -4.02, 71.26], [11.29, -6.03, 81.02], [4.15, -7.66, 89.48], [-3.51, -8.63, 97.06], [-11.49, -8.66, 104.21]] },
};

/** Wind every triangle counter-clockwise seen from where its normals point. */
function windOutward(pos: number[], nrm: number[]): void {
  const at = (arr: number[], i: number) => new THREE.Vector3(arr[i], arr[i + 1], arr[i + 2]);
  for (let i = 0; i < pos.length; i += 9) {
    const a = at(pos, i), b = at(pos, i + 3), c = at(pos, i + 6);
    const n = at(nrm, i).add(at(nrm, i + 3)).add(at(nrm, i + 6));
    if (b.sub(a).cross(c.sub(a)).dot(n) >= 0) continue;
    for (const arr of [pos, nrm]) {
      for (let k = 0; k < 3; k++) [arr[i + 3 + k], arr[i + 6 + k]] = [arr[i + 6 + k]!, arr[i + 3 + k]!];
    }
  }
}

function shell(s: Shell, segments = 48): THREE.BufferGeometry {
  const pos: number[] = [];
  const nrm: number[] = [];
  const lat = THREE.MathUtils.degToRad(s.lat);
  const a0 = THREE.MathUtils.degToRad(s.az[0]), a1 = THREE.MathUtils.degToRad(s.az[1]);
  const c = s.r * Math.cos(lat);
  const h = s.r * Math.sin(lat);
  const p = new THREE.Vector3(), n = new THREE.Vector3();
  const grid = (ni: number, nj: number, at: (i: number, j: number) => void) => {
    const v = (i: number, j: number) => { at(i / ni, j / nj); return [p.clone(), n.clone()] as const; };
    const push = (...corners: (readonly [THREE.Vector3, THREE.Vector3])[]) => {
      for (const [q, m] of corners) { pos.push(q.x, q.y, q.z); nrm.push(m.x, m.y, m.z); }
    };
    for (let i = 0; i < ni; i++) {
      for (let j = 0; j < nj; j++) {
        const q00 = v(i, j), q10 = v(i + 1, j), q11 = v(i + 1, j + 1), q01 = v(i, j + 1);
        push(q00, q10, q11, q00, q11, q01);
      }
    }
  };
  const round = (az: number, r: number, y: number) => p.set(r * Math.cos(az), y, r * Math.sin(az));
  grid(segments, 24, (i, j) => {
    const az = a0 + (a1 - a0) * i, t = -lat + 2 * lat * j;
    round(az, s.r * Math.cos(t), s.r * Math.sin(t));
    n.copy(p).normalize();
  });
  grid(segments, 8, (i, j) => {
    const az = a0 + (a1 - a0) * i;
    round(az, c, -h + 2 * h * j);
    n.set(-Math.cos(az), 0, -Math.sin(az));
  });
  for (const [az, out] of [[a0, -1], [a1, 1]] as const) {
    grid(12, 4, (i, j) => {
      const y = -h + 2 * h * i;
      const rim = Math.sqrt(s.r * s.r - y * y);
      round(az, c + (rim - c) * j, y);
      n.set(-Math.sin(az) * out, 0, Math.cos(az) * out);
    });
  }
  windOutward(pos, nrm);
  const g = new THREE.BufferGeometry();
  g.setAttribute("position", new THREE.Float32BufferAttribute(pos, 3));
  g.setAttribute("normal", new THREE.Float32BufferAttribute(nrm, 3));
  return g;
}

function plate(p: Plate): THREE.BufferGeometry {
  if (p.edge) return edgePlate(p, p.edge);
  const v = (q: V2) => new THREE.Vector2(q[0], q[1]);
  const shape = new THREE.Shape();
  if (p.smooth) shape.setFromPoints(new THREE.SplineCurve([...p.outline.map(v), v(p.outline[0]!)]).getPoints(p.outline.length * 6));
  else shape.setFromPoints(p.outline.map(v));
  for (const [x, z, r] of p.holes ?? []) shape.holes.push(new THREE.Path().absarc(x, z, r, 0, Math.PI * 2, true));
  for (const h of p.polyHoles ?? []) shape.holes.push(new THREE.Path(h.map(v)));
  const thick = p.hi - p.lo;
  const round = Math.min(thick * 0.25, 2);
  const g = new THREE.ExtrudeGeometry(shape, {
    depth: Math.max(thick - 2 * round, 0.001), bevelEnabled: true, bevelThickness: round, bevelSize: round * 0.6, bevelOffset: -round * 0.6,
    bevelSegments: 2, curveSegments: 16,
  });
  // The shape lies in its first two axes; the extrusion runs along the thin one.
  g.translate(0, 0, round);
  // The shape lies in x and y and its thickness runs along z: turn that to
  // x and z, the thickness along y from lo. The map is a mirror, so the
  // faces are turned back to face out (the normals follow the map).
  g.applyMatrix4(new THREE.Matrix4().set(1, 0, 0, 0, 0, 0, 1, p.lo, 0, 1, 0, 0, 0, 0, 0, 1));
  const attrs = [g.attributes.position, g.attributes.normal, g.attributes.uv].filter((a) => a !== undefined);
  for (let i = 0; i < g.attributes.position!.count; i += 3) {
    for (const attr of attrs) {
      for (let k = 0; k < attr.itemSize; k++) {
        const t = attr.getComponent(i + 1, k);
        attr.setComponent(i + 1, k, attr.getComponent(i + 2, k));
        attr.setComponent(i + 2, k, t);
      }
    }
  }
  if (p.lean) {
    const [kx, kz] = p.lean;
    g.applyMatrix4(new THREE.Matrix4().set(1, 0, 0, 0, kx, 1, kz, 0, 0, 0, 1, 0, 0, 0, 0, 1));
  }
  if (p.uv) setPlateUv(g, p.uv);
  return g;
}

/** Piecewise linear through knots sorted either way, carried on past the ends. */
export function knotLine(knots: readonly V2[], x: number): number {
  const k = [...knots].sort((a, b) => a[0] - b[0]);
  let i = 0;
  while (i < k.length - 2 && x > k[i + 1]![0]) i++;
  const [x0, y0] = k[i]!, [x1, y1] = k[i + 1]!;
  return y0 + ((x - x0) * (y1 - y0)) / (x1 - x0);
}

function setPlateUv(g: THREE.BufferGeometry, uv: NonNullable<Plate["uv"]>) {
  const pos = g.attributes.position!;
  const out = new Float32Array(pos.count * 2);
  for (let i = 0; i < pos.count; i++) {
    out[i * 2] = knotLine(uv.u, pos.getX(i));
    out[i * 2 + 1] = uv.v[0] + uv.v[1] * pos.getZ(i);
  }
  g.setAttribute("uv", new THREE.Float32BufferAttribute(out, 2));
}

function lathe(l: Lathe): THREE.BufferGeometry {
  const g = new THREE.LatheGeometry(l.profile.map(([r, y]) => new THREE.Vector2(r, y)), l.sides);
  if (l.zAxisAt) g.rotateX(Math.PI / 2).translate(l.zAxisAt[0], l.zAxisAt[1], 0);
  const [a, b] = l.centre ?? [0, 0];
  if (l.axis === "x") g.rotateZ(-Math.PI / 2).translate(0, a, b);
  else if (l.axis === "z") g.rotateX(Math.PI / 2).translate(a, b, 0);
  else if (l.centre) g.translate(a, 0, b);
  return g;
}

function tube(t: Tube): THREE.BufferGeometry {
  const curve = new THREE.CatmullRomCurve3(t.points.map((p) => new THREE.Vector3(...p)));
  return new THREE.TubeGeometry(curve, t.points.length * 8, t.radius, 8, false);
}

function loft(l: Loft): THREE.BufferGeometry {
  const pos: number[] = [];
  const tri = (a: V3, b: V3, c: V3) => pos.push(...a, ...b, ...c);
  const n = l.flat.length;
  for (let r = 0; r + 1 < l.rings.length; r++) {
    const lo = l.rings[r]!, hi = l.rings[r + 1]!;
    for (let i = 0; i < n; i++) {
      const j = (i + 1) % n;
      tri(lo[i]!, lo[j]!, hi[j]!);
      tri(lo[i]!, hi[j]!, hi[i]!);
    }
  }
  const caps = THREE.ShapeUtils.triangulateShape(l.flat.map(([x, z]) => new THREE.Vector2(x, z)), []);
  const bottom = l.rings[0]!, top = l.rings[l.rings.length - 1]!;
  for (const t of caps) {
    const [a, b, c] = t as [number, number, number];
    tri(top[a]!, top[b]!, top[c]!);
    tri(bottom[a]!, bottom[c]!, bottom[b]!);
  }
  const g = new THREE.BufferGeometry();
  g.setAttribute("position", new THREE.Float32BufferAttribute(pos, 3));
  g.computeVertexNormals();
  return g;
}

function ring(r: Ring): THREE.BufferGeometry {
  const shape = new THREE.Shape().absarc(0, 0, r.r1, 0, Math.PI * 2, false);
  shape.holes.push(new THREE.Path().absarc(0, 0, r.r0, 0, Math.PI * 2, true));
  return new THREE.ExtrudeGeometry(shape, { depth: r.h, bevelEnabled: false, curveSegments: 48 }).rotateX(-Math.PI / 2);
}

/** Triangles with their normals, wound outward by `finish`. */
interface Tris {
  pos: number[];
  nrm: number[];
}
type Corner = readonly [THREE.Vector3, THREE.Vector3];
const tri = (m: Tris, ...cs: Corner[]) => {
  for (const [p, n] of cs) { m.pos.push(p.x, p.y, p.z); m.nrm.push(n.x, n.y, n.z); }
};
const quad = (m: Tris, a: Corner, b: Corner, c: Corner, d: Corner) => { tri(m, a, b, c); tri(m, a, c, d); };

/** Texture coordinates straight off x and z, for a part without measured ones. */
function planarUv(g: THREE.BufferGeometry): void {
  const pos = g.attributes.position!;
  const out = new Float32Array(pos.count * 2);
  for (let i = 0; i < pos.count; i++) { out[i * 2] = pos.getX(i); out[i * 2 + 1] = pos.getZ(i); }
  g.setAttribute("uv", new THREE.Float32BufferAttribute(out, 2));
}

function finish(m: Tris): THREE.BufferGeometry {
  windOutward(m.pos, m.nrm);
  const g = new THREE.BufferGeometry();
  g.setAttribute("position", new THREE.Float32BufferAttribute(m.pos, 3));
  g.setAttribute("normal", new THREE.Float32BufferAttribute(m.nrm, 3));
  planarUv(g);
  return g;
}

/** A plate whose edge follows a measured profile (`Plate["edge"]`): the
 * outline (counter-clockwise in x, z) moved inward along each corner's mitre
 * by the profile's insets. The edge is smooth round a corner, creased at one
 * that turns more than 40°. */
function edgePlate(p: Plate, edge: readonly V2[]): THREE.BufferGeometry {
  const m: Tris = { pos: [], nrm: [] };
  const out = p.outline.map(([x, z]) => new THREE.Vector2(x, z));
  if (THREE.ShapeUtils.isClockWise(out)) out.reverse();
  const n = out.length;
  const left = (d: THREE.Vector2) => new THREE.Vector2(-d.y, d.x);
  const crease = Math.cos(THREE.MathUtils.degToRad(40));
  const corners = out.map((q, i) => {
    const n1 = left(q.clone().sub(out[(i + n - 1) % n]!).normalize());
    const n2 = left(out[(i + 1) % n]!.clone().sub(q).normalize());
    // The mitre: 1 / cos of half the turn along the bisector, held to 4.
    const mitre = n1.clone().add(n2).divideScalar(Math.max(1 + n1.dot(n2), 0.125));
    return { q, mitre, inward: n1.dot(n2) < crease ? [n1, n2] : [n1.clone().add(n2).normalize()] };
  });
  const y = (k: number) => p.lo + edge[k]![1];
  const ring = (k: number) => corners.map((c) => c.q.clone().addScaledVector(c.mitre, edge[k]![0]));
  // The profile's normal at each point, in (outward, up): the turned tangent.
  const slope = edge.map((_, k) => {
    const a = edge[Math.max(k - 1, 0)]!, b = edge[Math.min(k + 1, edge.length - 1)]!;
    return [b[1] - a[1], b[0] - a[0]] as const;
  });
  const columns = corners.flatMap((c, i) => c.inward.map((w) => ({ i, w })));
  const at = (col: { i: number; w: THREE.Vector2 }, k: number): Corner => {
    const q = corners[col.i]!.q.clone().addScaledVector(corners[col.i]!.mitre, edge[k]![0]);
    const [o, u] = slope[k]!;
    return [new THREE.Vector3(q.x, y(k), q.y), new THREE.Vector3(-col.w.x * o, u, -col.w.y * o).normalize()];
  };
  for (let c = 0; c < columns.length; c++) {
    const a = columns[c]!, b = columns[(c + 1) % columns.length]!;
    if (a.i === b.i) continue;
    for (let k = 0; k + 1 < edge.length; k++) quad(m, at(a, k), at(b, k), at(b, k + 1), at(a, k + 1));
  }
  const holes = (p.holes ?? []).map(([x, z, r]) =>
    Array.from({ length: 32 }, (_, i) => new THREE.Vector2(x + r * Math.cos((i / 32) * Math.PI * 2), z + r * Math.sin((i / 32) * Math.PI * 2))));
  const last = edge.length - 1;
  for (const [k, up] of [[0, -1], [last, 1]] as const) {
    const contour = ring(k);
    const all = [...contour, ...holes.flat()];
    const nrm = new THREE.Vector3(0, up, 0);
    for (const f of THREE.ShapeUtils.triangulateShape(contour, holes)) {
      tri(m, ...f.map((i) => [new THREE.Vector3(all[i]!.x, y(k), all[i]!.y), nrm] as const));
    }
  }
  for (const h of holes) {
    const c = h.reduce((s, q) => s.add(q), new THREE.Vector2()).divideScalar(h.length);
    const wall = (q: THREE.Vector2, k: number): Corner => [new THREE.Vector3(q.x, y(k), q.y), new THREE.Vector3(c.x - q.x, 0, c.y - q.y).normalize()];
    for (let i = 0; i < h.length; i++) quad(m, wall(h[i]!, 0), wall(h[(i + 1) % h.length]!, 0), wall(h[(i + 1) % h.length]!, last), wall(h[i]!, last));
  }
  const g = finish(m);
  if (p.lean) g.applyMatrix4(new THREE.Matrix4().set(1, 0, 0, 0, p.lean[0], 1, p.lean[1], 0, 0, 0, 1, 0, 0, 0, 0, 1));
  if (p.uv) setPlateUv(g, p.uv);
  return g;
}

function ribs(r: Ribs): THREE.BufferGeometry {
  const m: Tris = { pos: [], nrm: [] };
  const curve = new THREE.CatmullRomCurve3(r.points.map((p) => new THREE.Vector3(...p)));
  const f = curve.computeFrenetFrames(r.n - 1, false);
  const c = Array.from({ length: r.n }, (_, i) => curve.getPointAt(i / (r.n - 1)));
  const round = (i: number, s: number) => {
    const a = (s / r.sides) * Math.PI * 2;
    return f.normals[i]!.clone().multiplyScalar(Math.cos(a)).addScaledVector(f.binormals[i]!, Math.sin(a));
  };
  const side = (i: number, rad: number, s: number): Corner => [c[i]!.clone().addScaledVector(round(i, s), rad), round(i, s)];
  for (let i = 0; i + 1 < r.n; i++) {
    const rad = r.r[i % 2]!;
    for (let s = 0; s < r.sides; s++) quad(m, side(i, rad, s), side(i + 1, rad, s), side(i + 1, rad, s + 1), side(i, rad, s + 1));
  }
  // At each station the step between a core and a rib (facing back into a
  // rib, forward out of one); at the two ends the core's closing disc.
  for (let i = 0; i < r.n; i++) {
    const end = i === 0 || i === r.n - 1;
    const [r0, r1] = end ? [0, r.r[0]] : [r.r[0], r.r[1]];
    const back = i === 0 || (!end && i % 2 === 1);
    const t = f.tangents[i]!.clone().multiplyScalar(back ? -1 : 1);
    const flat = (rad: number, s: number): Corner => [c[i]!.clone().addScaledVector(round(i, s), rad), t];
    for (let s = 0; s < r.sides; s++) quad(m, flat(r0, s), flat(r1, s), flat(r1, s + 1), flat(r0, s + 1));
  }
  return finish(m);
}

function sweep(s: Sweep): THREE.BufferGeometry {
  const m: Tris = { pos: [], nrm: [] };
  const k = s.radii;
  const slope = (j: number) => {
    const a = k[Math.max(j - 1, 0)]!, b = k[Math.min(j + 1, k.length - 1)]!;
    return (b[1] - a[1]) / (b[0] - a[0]);
  };
  const at = (j: number, i: number): Corner => {
    const [x, r] = k[j]!;
    const a = (i / s.segments) * (Math.PI / 2);
    return [new THREE.Vector3(x, r * Math.sin(a), s.z - r * Math.cos(a)), new THREE.Vector3(-slope(j), Math.sin(a), -Math.cos(a)).normalize()];
  };
  const wall = (j: number, top: boolean): Corner => [new THREE.Vector3(k[j]![0], top ? k[j]![1] : 0, s.z), new THREE.Vector3(0, 0, 1)];
  for (let j = 0; j + 1 < k.length; j++) {
    for (let i = 0; i < s.segments; i++) quad(m, at(j, i), at(j + 1, i), at(j + 1, i + 1), at(j, i + 1));
    quad(m, wall(j, false), wall(j + 1, false), wall(j + 1, true), wall(j, true));
  }
  const g = finish(m);
  if (s.uv) setPlateUv(g, s.uv);
  return g;
}

function group(gp: Group): THREE.BufferGeometry {
  const parts = gp.parts.map((p) => {
    let g = build(p);
    if (g.index) g = g.toNonIndexed();
    for (const name of Object.keys(g.attributes)) if (name !== "position" && name !== "normal" && name !== "uv") g.deleteAttribute(name);
    if (!g.attributes.uv) planarUv(g);
    g.clearGroups();
    return g;
  });
  const g = mergeGeometries(parts)!;
  if (gp.uv) setPlateUv(g, gp.uv);
  return g;
}

function build(p: Part): THREE.BufferGeometry {
  return p.kind === "shell" ? shell(p)
    : p.kind === "plate" ? plate(p)
    : p.kind === "lathe" ? lathe(p)
    : p.kind === "tube" ? tube(p)
    : p.kind === "ball" ? new THREE.SphereGeometry(p.r, 32, 24).translate(...p.at)
    : p.kind === "ring" ? ring(p)
    : p.kind === "quad" ? new THREE.PlaneGeometry(p.w, p.h).rotateX(-Math.PI / 2)
    : p.kind === "ribs" ? ribs(p)
    : p.kind === "sweep" ? sweep(p)
    : p.kind === "group" ? group(p)
    : p.kind === "loft" ? loft(p)
    : new THREE.CircleGeometry(p.r, 64).rotateX(-Math.PI / 2);
}

const made = new Map<string, THREE.BufferGeometry>();

/** The geometry of a part, made once and shared. */
export function partGeometry(key: string): THREE.BufferGeometry | null {
  const hit = made.get(key);
  if (hit) return hit;
  // The scene's own VRML spheres name their radius.
  const sphere = /^sphere:([\d.]+)$/.exec(key);
  if (sphere) {
    const g = new THREE.SphereGeometry(Number(sphere[1]), 48, 32);
    made.set(key, g);
    return g;
  }
  const p = PARTS[key] ?? FILES_PARTS[key] ?? MESSAGE_PARTS[key] ?? KEYBOARD_PARTS[key] ?? ACCOUNTS_PARTS[key] ?? POD_PARTS[key] ?? CD_PLAYER_PARTS[key] ?? LIVE_PARTS[key] ?? SETTINGS_PARTS[key];
  if (!p) return null;
  const g = build(p);
  made.set(key, g);
  return g;
}
