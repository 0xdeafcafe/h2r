// GameHilite's two textures (docs/live/web/xdash/engine.md, "GameHilite"), painted
// from numbers measured on the retail files with xpr.py; no retail texture
// ships. Both are 512 x 64, opaque, row 0 at v = 0 (Direct3D's way round).
// The measurements and the fit are in
// docs/live/web/notes/2026-11-30-gamehilite-textures.md.

import * as THREE from "three";

export const HILITE_W = 512;
export const HILITE_H = 64;

type Rgb = readonly [number, number, number];

/** GameHilite_01, the selected bar: a yellow green, darkest through the
 * middle, lighter towards every edge, with a flat light plateau beyond two
 * cuts (top right, bottom left). */
export const GAME_HILITE_01 = {
  /** Green down from the top row (row 0) and up from row 62, 0 to 31 rows
   * in: the mean over columns 64-447 of the two halves. Its last value is the
   * middle's green. */
  edge: [190, 185, 181, 177, 174, 169, 165, 161, 156, 152, 149, 145, 141, 140, 137, 133, 130, 127, 125, 125, 122, 119, 119, 117, 117, 115, 114, 114, 114, 114, 114, 114],
  /** A column counts as this many rows (fitted). */
  aspect: 0.9,
  /** The edges' glows combine as a screen: e = a + b - a * b / screen (fitted). */
  screen: 110,
  /** The plateaus: x >= a + b * y at the top right, x < a + b * y at the bottom left. */
  cutTopRight: [479.68, 0.9677],
  cutBottomLeft: [-17.65, 0.5553],
  plateau: [177, 207, 0] as Rgb,
  /** Red against green, a least-squares line over every texel; blue is 0. */
  red: [-2.75, 0.8688],
} as const;

/** The outline texture (the List's unselected bar): a dark fill and a
 * four texel line along the bottom, up the right side and along two 45
 * degree cuts; no line along the top or the left end. */
export const OUTLINE = {
  fill: [5, 34, 0] as Rgb,
  /** The line's path, its centre in texture coordinates (texel x spans
   * x..x+1; x right, y down): the top right cut, the right side, the bottom,
   * the bottom left cut. */
  path: [[481.5, 1], [508, 27.5], [508, 60], [26.5, 60], [4, 37.5]] as readonly (readonly [number, number])[],
  /** Across the line by distance from its centre: the core within 0.5 texels
   * (a little brighter along the cuts), the shoulder at 1.5, the halo out to
   * 3.5. */
  core: [80, 124, 32] as Rgb,
  cutCore: [83, 128, 32] as Rgb,
  shoulderIn: [43, 79, 16] as Rgb,
  shoulderOut: [40, 72, 16] as Rgb,
  halo: [8, 36, 0] as Rgb,
  /** Outside the line along the texture's right and bottom edges. */
  rim: [0, 20, 0] as Rgb,
} as const;

const clamp8 = (v: number) => Math.max(0, Math.min(255, Math.round(v)));

/** GameHilite_01's green at texel (x, y). */
export function gameHiliteGreen(x: number, y: number): number {
  const T = GAME_HILITE_01;
  const [ta, tb] = T.cutTopRight, [ba, bb] = T.cutBottomLeft;
  if (x >= ta + tb * y || x < ba + bb * y) return T.plateau[1];
  const base = T.edge[T.edge.length - 1]!;
  const glow = (d: number) => {
    if (d <= 0) return T.edge[0]! - base;
    if (d >= T.edge.length - 1) return 0;
    const i = Math.floor(d), t = d - i;
    return T.edge[i]! * (1 - t) + T.edge[i + 1]! * t - base;
  };
  const A = T.aspect;
  // Distances in rows to the top, bottom, ends and the two cuts.
  const ds = [
    y, 62 - y, x / A, (HILITE_W - 1 - x) / A,
    (ta + tb * y - x) / A / Math.hypot(1, tb / A),
    (x - ba - bb * y) / A / Math.hypot(1, bb / A),
  ];
  let e = 0;
  for (const d of ds) {
    const f = glow(d);
    e = e + f - (e * f) / T.screen;
  }
  return base + e;
}

/** Paint GameHilite_01 as RGBA bytes, row 0 first. */
export function paintGameHilite(): Uint8Array {
  const out = new Uint8Array(HILITE_W * HILITE_H * 4);
  const [ra, rb] = GAME_HILITE_01.red;
  for (let y = 0; y < HILITE_H; y++) {
    for (let x = 0; x < HILITE_W; x++) {
      const g = gameHiliteGreen(x, y);
      const plateau = g === GAME_HILITE_01.plateau[1];
      const i = (y * HILITE_W + x) * 4;
      out[i] = plateau ? GAME_HILITE_01.plateau[0] : clamp8(ra + rb * g);
      out[i + 1] = clamp8(g);
      out[i + 2] = 0;
      out[i + 3] = 255;
    }
  }
  return out;
}

const segDistance = (px: number, py: number, a: readonly [number, number], b: readonly [number, number]) => {
  const dx = b[0] - a[0], dy = b[1] - a[1];
  const t = Math.max(0, Math.min(1, ((px - a[0]) * dx + (py - a[1]) * dy) / (dx * dx + dy * dy)));
  return Math.hypot(px - a[0] - t * dx, py - a[1] - t * dy);
};

/** Paint the outline texture as RGBA bytes, row 0 first. */
export function paintOutline(): Uint8Array {
  const O = OUTLINE;
  const out = new Uint8Array(HILITE_W * HILITE_H * 4);
  const mix = (a: Rgb, b: Rgb, t: number): Rgb => [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t];
  for (let y = 0; y < HILITE_H; y++) {
    for (let x = 0; x < HILITE_W; x++) {
      // Texel centres sit at +0.5.
      const cx = x + 0.5, cy = y + 0.5;
      let d = Infinity, near = 0;
      for (let k = 0; k + 1 < O.path.length; k++) {
        const dk = segDistance(cx, cy, O.path[k]!, O.path[k + 1]!);
        if (dk < d) { d = dk; near = k; }
      }
      // Beyond the right side or the bottom: the rim.
      const outside = (near === 1 && cx > O.path[1]![0]) || (near === 2 && cy > O.path[2]![1]);
      const core = near === 0 || near === 3 ? O.cutCore : O.core;
      // Which side of the nearest segment: in towards the bar's middle, or out.
      const [a, b] = [O.path[near]!, O.path[near + 1]!];
      const side = (b[0] - a[0]) * (cy - a[1]) - (b[1] - a[1]) * (cx - a[0]);
      const shoulder = side > 0 ? O.shoulderIn : O.shoulderOut;
      let c: Rgb;
      if (d <= 0.5) c = core;
      else if (d <= 1.5) c = mix(core, shoulder, d - 0.5);
      else if (outside) c = d <= 2.5 ? mix(shoulder, O.rim, d - 1.5) : O.rim;
      else if (d <= 2.5) c = mix(shoulder, O.halo, d - 1.5);
      else if (d <= 3.5) c = O.halo;
      else c = O.fill;
      const i = (y * HILITE_W + x) * 4;
      out[i] = clamp8(c[0]);
      out[i + 1] = clamp8(c[1]);
      out[i + 2] = clamp8(c[2]);
      out[i + 3] = 255;
    }
  }
  return out;
}

const made = new Map<string, THREE.DataTexture>();

/** One texture of each, made once and shared by every GameHilite. */
export function hiliteTexture(which: "GameHilite_01" | "outline"): THREE.DataTexture {
  const hit = made.get(which);
  if (hit) return hit;
  const t = new THREE.DataTexture(which === "outline" ? paintOutline() : paintGameHilite(), HILITE_W, HILITE_H, THREE.RGBAFormat);
  t.colorSpace = THREE.NoColorSpace;
  t.magFilter = THREE.LinearFilter;
  t.minFilter = THREE.LinearMipmapLinearFilter;
  t.generateMipmaps = true;
  t.wrapS = t.wrapT = THREE.ClampToEdgeWrapping;
  t.needsUpdate = true;
  made.set(which, t);
  return t;
}
