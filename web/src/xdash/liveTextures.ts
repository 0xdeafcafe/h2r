// The five textures of the retail Live Today scene (livetoday.xip), painted
// from numbers measured on the retail files with xpr.py; no retail texture
// ships. All are opaque DXT (alpha 255 everywhere), row 0 at v = 0
// (Direct3D's way round), and only their RGB is drawn: the scene's
// materials are MK_MODULATE (materials.cpp:742-761), alpha = the pulse.
// The measurements and the fits are in
// docs/live/web/notes/2026-11-30-live-today.md.
//
// Every fitted number below was measured on the decoded texture, over the
// texels its mesh's UVs cover (Highlight_05-08, Line07, footer, header),
// unless a comment says otherwise. Sources: [data] measured, [derived]
// computed from measured numbers, by-eye (with why).

import * as THREE from "three";

export type LiveTextureName = "button" | "highlight" | "LiveChrome" | "footer" | "Live_header";

type Rgb = readonly [number, number, number];
type Knots = readonly (readonly [number, number])[];

/** [data] xpr.py: button and highlight 256 x 32 DXT1, LiveChrome 256 x 256
 * DXT3, footer 512 x 64 DXT1, Live_header 1024 x 128 DXT1. */
export const LIVE_SIZE: Record<LiveTextureName, readonly [number, number]> = {
  button: [256, 32],
  highlight: [256, 32],
  LiveChrome: [256, 256],
  footer: [512, 64],
  Live_header: [1024, 128],
};

/** Piecewise linear through values at knot xs, clamped at the ends. */
function pl(xs: readonly number[], vs: readonly number[], x: number): number {
  const n = xs.length;
  if (x <= xs[0]!) return vs[0]!;
  if (x >= xs[n - 1]!) return vs[n - 1]!;
  let i = 0;
  while (x > xs[i + 1]!) i++;
  const t = (x - xs[i]!) / (xs[i + 1]! - xs[i]!);
  return vs[i]! * (1 - t) + vs[i + 1]! * t;
}

/** A curve y(x) through (x, y) knots: cubic Hermite, tangents by central
 * differences (non-uniform Catmull-Rom), clamped at the ends. */
export function curveAt(k: Knots, x: number): number {
  const n = k.length;
  if (x <= k[0]![0]) return k[0]![1];
  if (x >= k[n - 1]![0]) return k[n - 1]![1];
  let i = 0;
  while (x >= k[i + 1]![0]) i++;
  const slope = (j: number) =>
    j === 0 ? (k[1]![1] - k[0]![1]) / (k[1]![0] - k[0]![0])
    : j === n - 1 ? (k[n - 1]![1] - k[n - 2]![1]) / (k[n - 1]![0] - k[n - 2]![0])
    : (k[j + 1]![1] - k[j - 1]![1]) / (k[j + 1]![0] - k[j - 1]![0]);
  const h = k[i + 1]![0] - k[i]![0], t = (x - k[i]![0]) / h;
  const t2 = t * t, t3 = t2 * t;
  return (2 * t3 - 3 * t2 + 1) * k[i]![1] + (t3 - 2 * t2 + t) * h * slope(i) + (-2 * t3 + 3 * t2) * k[i + 1]![1] + (t3 - t2) * h * slope(i + 1);
}

const clamp8 = (v: number) => Math.max(0, Math.min(255, Math.round(v)));

// ---------------------------------------------------------------- button

/** button, the unlit menu bar: a light glossy top over a darker body, both a
 * row profile plus a column offset; the body's top corners are two chamfers,
 * so the gloss runs down both ends. Blue equals red [data: within 2 levels
 * on the fitted profiles]. The four columns at each end (the bar's rim) are
 * flat per column. */
export const BUTTON = {
  /** [data] The body's outline, texel centres at +0.5: below y = top, right of
   * the chamfer x + y = chamferLeft, left of x - 2y = chamferRight, between
   * left and right; blended over `soft` texels. Read off the green channel's
   * gloss-to-body step, then refined by least squares (2.7 levels RMS). */
  body: { top: 15.3, chamferLeft: 26.5, chamferRight: 213, left: 3.5, right: 251.5, soft: 1.2 },
  /** Column offsets' knots (x). */
  knots: [4, 8, 16, 32, 64, 96, 128, 160, 192, 224, 236, 240, 244, 248, 251],
  /** [data] Gloss red and green by row 0-14 (row 14 holds below, the ends'
   * gloss), and their column offsets at the knots: least squares over
   * columns 4-251 with the body outline above. */
  glossRow: {
    r: [16.9, 42.6, 68.7, 68.9, 66.1, 64.3, 62.6, 60.9, 56.2, 53.5, 50.0, 47.2, 44.9, 44.9, 38.3],
    g: [48.2, 70.6, 93.7, 93.8, 94.5, 94.9, 95.0, 95.1, 93.1, 89.8, 86.0, 82.5, 79.3, 79.3, 74.4],
  },
  glossX: {
    r: [-6.5, -5.2, -6.7, -5.8, -4.9, -2.4, 0, 1.1, 1.8, 1.8, 1.5, 0.9, 1.7, 0.8, 0.5],
    g: [-7.7, -5.7, -6.8, -5.9, -4.5, -2.7, 0, 1.1, 1.8, 3.1, 3.8, 3.2, -1.2, -6.9, -7.6],
  },
  /** [data] Body red and green by row 15-31 (row 15 holds above), and their
   * column offsets: the far end darkens over its last 12 columns. */
  bodyRow: {
    r: [8.0, 8.4, 9.2, 9.1, 9.2, 9.2, 9.1, 9.0, 9.0, 9.0, 9.0, 9.0, 8.9, 9.5, 9.4, 8.0, 7.9],
    g: [55.3, 55.7, 56.5, 56.5, 56.6, 56.5, 56.4, 56.3, 56.3, 56.3, 56.3, 56.3, 56.3, 56.1, 55.6, 48.6, 48.2],
  },
  bodyX: {
    r: [6.3, 1.9, 2.2, 2.1, 0.5, 0.8, 0, -1.2, -0.9, -1.2, -3.5, -3.5, -3.1, -5.1, -11.5],
    g: [3.7, 1.4, 1.5, 1.0, 0.3, 0.5, 0, -1.4, -2.5, -2.4, -2.2, -1.7, -10.5, -20.5, -28.2],
  },
  /** [data] Columns 0-3 and 252-255: each column's mean over rows 1-30. */
  ends: {
    0: [30, 76, 27], 1: [13, 56, 11], 2: [16, 59, 15], 3: [28, 71, 25],
    252: [18, 49, 16], 253: [9, 39, 9], 254: [8, 41, 8], 255: [13, 51, 9],
  } as Record<number, Rgb>,
} as const;

/** The share of texel (x, y) inside the button's body, 0 to 1. */
export function buttonBody(x: number, y: number): number {
  const b = BUTTON.body;
  const cx = x + 0.5, cy = y + 0.5;
  const s = Math.min(cy - b.top, (cx + cy - b.chamferLeft) / Math.SQRT2, (b.chamferRight - cx + 2 * cy) / Math.sqrt(5), cx - b.left, b.right - cx);
  return Math.max(0, Math.min(1, s / b.soft + 0.5));
}

/** button's RGB at texel (x, y), unrounded. */
export function buttonTexel(x: number, y: number): Rgb {
  const B = BUTTON;
  const end = B.ends[x];
  if (end) return end;
  const m = buttonBody(x, y);
  const gi = Math.min(y, 14), bi = Math.max(0, y - 15);
  const r = (1 - m) * (B.glossRow.r[gi]! + pl(B.knots, B.glossX.r, x)) + m * (B.bodyRow.r[bi]! + pl(B.knots, B.bodyX.r, x));
  const g = (1 - m) * (B.glossRow.g[gi]! + pl(B.knots, B.glossX.g, x)) + m * (B.bodyRow.g[bi]! + pl(B.knots, B.bodyX.g, x));
  return [r, g, r];
}

// ------------------------------------------------------------- highlight

/** highlight, the lit menu bar: gold, brightest at rows 16-18, a row profile
 * times a column gain that falls off over the last ~20 columns at each end
 * (a rank-one fit per channel). Columns 0-3 are the green rim, flat per
 * column. */
export const HIGHLIGHT = {
  /** [data] Per-channel row profile (rows 0-31), at the gain's 1 (column 128):
   * least squares over columns 4-255. */
  row: {
    r: [103.6, 135.1, 151.2, 151.3, 162.8, 169.7, 176.5, 183.3, 186.0, 188.2, 189.8, 189.4, 193.6, 192.9, 201.7, 214.5, 223.3, 223.2, 223.0, 218.1, 221.0, 212.4, 204.7, 196.6, 196.1, 185.3, 174.6, 163.7, 155.3, 144.4, 133.5, 122.6],
    g: [77.7, 107.2, 122.4, 122.5, 129.6, 135.2, 141.1, 147.0, 151.1, 153.2, 155.0, 155.0, 157.7, 157.2, 163.4, 172.1, 175.3, 175.2, 174.7, 169.5, 168.4, 160.0, 152.3, 144.4, 140.0, 129.4, 119.0, 109.3, 105.1, 96.1, 88.1, 80.1],
    b: [41.1, 66.9, 80.1, 80.2, 79.2, 80.3, 81.7, 83.1, 82.5, 82.8, 82.7, 81.7, 82.7, 83.4, 78.8, 71.1, 67.3, 67.3, 66.9, 61.7, 56.5, 53.5, 50.5, 48.3, 40.4, 37.3, 34.2, 31.2, 24.3, 24.1, 23.9, 23.8],
  },
  knots: [4, 6, 8, 10, 12, 14, 16, 20, 24, 32, 64, 128, 192, 224, 232, 236, 240, 244, 246, 248, 250, 252, 253, 254, 255],
  /** [data] Per-channel column gain at the knots (the same fit). */
  gain: {
    r: [0.505, 0.592, 0.689, 0.76, 0.834, 0.879, 0.928, 0.977, 0.981, 0.986, 0.989, 1, 1.011, 1.017, 1.018, 1.02, 1.013, 0.955, 0.917, 0.845, 0.8, 0.671, 0.58, 0.52, 0.476],
    g: [0.498, 0.571, 0.639, 0.7, 0.772, 0.827, 0.883, 0.955, 0.973, 0.979, 0.984, 1, 1.016, 1.025, 1.025, 1.012, 0.987, 0.902, 0.853, 0.79, 0.762, 0.627, 0.516, 0.46, 0.444],
    b: [0.583, 0.638, 0.642, 0.655, 0.713, 0.748, 0.806, 0.881, 0.913, 0.947, 0.957, 1, 1.027, 1.047, 1.034, 1.024, 0.975, 0.905, 0.838, 0.828, 0.837, 0.616, 0.38, 0.274, 0.26],
  },
  /** [data] Columns 0-3: each column's mean over rows 1-30. */
  ends: { 0: [38, 76, 24], 1: [63, 51, 16], 2: [66, 51, 18], 3: [65, 60, 23] } as Record<number, Rgb>,
} as const;

/** highlight's RGB at texel (x, y), unrounded. */
export function highlightTexel(x: number, y: number): Rgb {
  const H = HIGHLIGHT;
  const end = H.ends[x];
  if (end) return end;
  return [H.row.r[y]! * pl(H.knots, H.gain.r, x), H.row.g[y]! * pl(H.knots, H.gain.g, x), H.row.b[y]! * pl(H.knots, H.gain.b, x)];
}

// ------------------------------------------------------------ LiveChrome

/** LiveChrome, the frame's chrome (Line07): a blurred grey reflection. Its
 * soft light and dark is a 9 x 9 gradient mesh, one node every 255/8 texels,
 * blended bilinearly, plus one Gaussian highlight (the bright patch up and
 * left), clipped at 255. Red and blue sit a level or two over green. The
 * reflection's streaks, finer than the mesh, are dropped (6.4 levels RMS). */
export const LIVE_CHROME = {
  /** [data] Green at the mesh's nodes, row by row from the top: least squares
   * over the covered texels (saturated ones out), with a light smoothness
   * term so the nodes outside the cover stay plausible. */
  mesh: [
    [81, 89, 98, 104, 112, 126, 132, 110, 83],
    [88, 103, 111, 103, 106, 107, 108, 86, 72],
    [95, 103, 114, 124, 124, 106, 94, 80, 67],
    [110, 99, 95, 98, 104, 104, 103, 93, 71],
    [87, 67, 58, 68, 71, 62, 59, 70, 69],
    [77, 59, 54, 64, 61, 50, 46, 51, 58],
    [87, 76, 69, 77, 70, 55, 44, 41, 43],
    [77, 65, 64, 71, 69, 58, 46, 36, 28],
    [60, 55, 57, 63, 64, 59, 48, 32, 15],
  ],
  /** [data] The highlight: centre (texels), sigma along x and y, peak (green
   * added). Grid search with the mesh refitted at each. */
  blob: { x: 68, y: 70, sx: 26, sy: 54, peak: 204 },
  /** [data] Red minus green, blue minus green: means over the covered texels. */
  tint: [1, 2],
} as const;

/** LiveChrome's RGB at texel (x, y), unrounded. */
export function chromeTexel(x: number, y: number): Rgb {
  const C = LIVE_CHROME;
  const n = C.mesh.length - 1, step = 255 / n;
  const fx = Math.min(n - 1e-9, (x + 0.5) / step), fy = Math.min(n - 1e-9, (y + 0.5) / step);
  const i = Math.floor(fx), j = Math.floor(fy), tx = fx - i, ty = fy - j;
  const m = C.mesh;
  let g = (m[j]![i]! * (1 - tx) + m[j]![i + 1]! * tx) * (1 - ty) + (m[j + 1]![i]! * (1 - tx) + m[j + 1]![i + 1]! * tx) * ty;
  const b = C.blob;
  g += b.peak * Math.exp(-0.5 * (((x + 0.5 - b.x) / b.sx) ** 2 + ((y + 0.5 - b.y) / b.sy) ** 2));
  g = Math.min(255, g);
  return [g + C.tint[0], g, g + C.tint[1]];
}

// ------------------------------------------------- footer and Live_header

/** A band between two curves; its colour along it is piecewise linear at the
 * texture's knots, across it linear: a + b (t - 0.5), t 0 at the top curve, 1
 * at the bottom. Red and blue share one value. */
interface Band {
  readonly rb: { readonly a: readonly number[]; readonly b: readonly number[] };
  readonly g: { readonly a: readonly number[]; readonly b: readonly number[] };
}

/** The colour of texel row y in a column cut into bands at the given edges
 * (spans[i] = [top, bottom)), each band's share the texel row's overlap with
 * it, the rest the background. */
function bandsTexel(spans: readonly (readonly [number, number])[], bands: readonly Band[], knots: readonly number[], bg: Rgb, x: number, y: number): Rgb {
  let rb = 0, g = 0, rest = 1;
  for (let i = 0; i < spans.length; i++) {
    const [top, bot] = spans[i]!;
    const lo = Math.max(y, top), hi = Math.min(y + 1, bot);
    if (hi <= lo) continue;
    const w = hi - lo, t = Math.max(0, Math.min(1, ((lo + hi) / 2 - top) / Math.max(1e-6, bot - top))) - 0.5;
    const B = bands[i]!;
    rb += w * (pl(knots, B.rb.a, x) + pl(knots, B.rb.b, x) * t);
    g += w * (pl(knots, B.g.a, x) + pl(knots, B.g.b, x) * t);
    rest -= w;
  }
  return [rb + rest * bg[0], g + rest * bg[1], rb + rest * bg[2]];
}

/** footer: a grey blade on green. Down a column: the dark rim (RIM rows above
 * U), the lighter upper band (U to the crease C), the lower band (C to the
 * bottom edge B). The blade runs off both ends (it wraps). Dropped: the
 * one-texel light line round the blade's outline, and the right end's curl
 * finer than the curves' knots. */
export const FOOTER = {
  /** [data] Curves read off the blue channel's steps (green is ~5 blue, the
   * blade 13-74), at x (texel centres). */
  U: [[0, 12], [8, 10], [16, 16], [24, 16], [32, 20], [40, 22], [48, 23], [64, 24], [96, 25], [128, 24], [160, 22], [192, 19], [224, 16], [256, 13], [288, 10], [320, 7], [352, 4], [384, 2], [416, 1], [448, 3], [472, 4], [480, 4], [488, 8], [496, 12], [504, 16], [511, 24]],
  C: [[0, 24], [8, 24], [16, 22], [24, 23], [32, 26], [48, 29], [64, 32], [96, 34], [128, 34], [160, 33], [192, 32], [224, 29], [256, 27], [288, 24], [320, 22], [352, 22], [384, 24], [416, 31], [432, 35], [448, 39], [464, 42], [472, 41], [480, 31], [488, 28], [504, 29], [511, 29]],
  B: [[0, 30], [8, 39], [16, 44], [24, 48], [32, 52], [48, 56], [64, 59], [80, 59], [96, 56], [128, 57], [160, 54], [192, 51], [224, 47], [256, 44], [288, 42], [320, 41], [352, 43], [384, 48], [416, 56], [448, 62], [464, 63.5], [480, 63.5], [488, 63], [496, 60], [504, 55], [511, 52]],
  /** [data] The rim's width in rows: U minus the blade's first row, 5-7 along
   * its length. */
  RIM: 6,
  /** [data] The green round the blade: least squares with the bands. */
  background: [6.5, 64.4, 6.5] as Rgb,
  knots: [0, 16, 32, 64, 96, 128, 160, 192, 224, 256, 288, 320, 352, 384, 416, 448, 464, 480, 496, 511],
  /** [data] Least squares over the covered texels, with a second-difference
   * smoothness term along the knots (weight 60). */
  bands: [
    { // the rim
      rb: { a: [18, 21, 23, 23, 21, 20, 19, 19, 19, 19, 20, 23, 25, 26, 27, 27, 25, 22, 22, 25], b: [24, 20, 15, 10, 6, 1, -2, -5, -7, -6, -5, -5, -4, -3, 1, 6, 11, 15, 20, 24] },
      g: { a: [63, 61, 57, 52, 47, 44, 43, 44, 44, 44, 44, 45, 47, 48, 50, 52, 54, 55, 49, 40], b: [-24, -31, -37, -42, -45, -46, -46, -47, -48, -46, -45, -43, -42, -41, -40, -38, -36, -33, -29, -25] },
    },
    { // the upper band
      rb: { a: [31, 40, 46, 46, 42, 38, 36, 37, 38, 40, 42, 44, 47, 52, 58, 63, 64, 59, 52, 43], b: [5, 5, 4, 2, -1, -2, -3, -2, 0, 2, 5, 9, 14, 20, 26, 30, 32, 30, 22, 13] },
      g: { a: [43, 47, 52, 55, 55, 55, 55, 56, 57, 58, 58, 59, 60, 63, 67, 70, 69, 63, 56, 47], b: [6, 6, 5, 4, 2, 2, 3, 5, 7, 9, 11, 14, 18, 23, 27, 30, 31, 29, 22, 13] },
    },
    { // the lower band
      rb: { a: [30, 38, 41, 37, 27, 19, 15, 14, 17, 21, 25, 29, 35, 41, 45, 48, 53, 55, 45, 26], b: [-5, 2, 8, 10, 9, 6, 2, -2, -3, -3, -1, -1, -4, -10, -15, -15, -10, -3, 2, 4] },
      g: { a: [56, 51, 51, 51, 46, 43, 43, 45, 46, 46, 48, 49, 52, 55, 56, 57, 60, 62, 52, 37], b: [30, 26, 21, 16, 11, 9, 9, 10, 10, 8, 6, 4, 1, -2, -5, -5, 0, 7, 16, 27] },
    },
  ] as readonly Band[],
} as const;

/** footer's RGB at texel (x, y), unrounded. */
export function footerTexel(x: number, y: number): Rgb {
  const F = FOOTER;
  const cx = x + 0.5;
  const u = curveAt(F.U, cx), c = Math.max(u, curveAt(F.C, cx)), b = Math.max(c, curveAt(F.B, cx));
  return bandsTexel([[u - F.RIM, u], [u, c], [c, b]], F.bands, F.knots, F.background, x, y);
}

/** Live_header: the header band. Green above; down a column: the outer grey
 * line (S1-S2), a darker gap (S2-S3), the inner grey line fading to dark
 * (S3-S4), the fill (S4 to the rim), the rim (rows 117-127). At the left the
 * lines arch over the logo's pocket; at the right they are two thin lines
 * with a hump. The pocket, the fill between x = POCKET.left and its slanted
 * right edge, is the pocket's own dark: the XBOX LIVE logo drawn there in
 * the retail file is left out (the app writes its own LIVE there). Dropped:
 * the logo and its glow, and the grey streaks in the fill under the lines
 * right of the pocket. */
export const LIVE_HEADER = {
  /** [data] Curves read off a per-texel class map (green: G >= 58, R < 16;
   * black: all < 14; dark green: R, B < 14; light grey: G >= 38; else mid
   * grey), at x (texel centres). Where a curve leaves the texture (the arch's
   * top) the knots run past row 0. */
  S1: [[0, 104], [8, 86], [16, 60], [24, 48], [32, 40], [40, 32], [48, 28], [56, 23], [64, 18], [72, 15], [80, 12], [88, 8], [96, 4], [104, 0], [128, -6], [160, -8], [192, -6], [224, -3], [248, 1], [256, 4], [272, 8], [288, 13], [304, 18], [320, 22], [336, 27], [352, 39], [368, 44], [384, 50], [400, 55], [432, 65], [464, 75], [480, 79], [496, 81], [512, 84], [544, 87], [576, 88], [608, 87], [640, 84], [672, 82], [704, 79], [736, 72], [768, 71], [800, 67], [832, 64], [864, 63], [896, 63], [912, 64], [928, 71], [960, 79], [976, 85], [992, 91], [1008, 101], [1023, 115]],
  S2: [[0, 112], [8, 97], [16, 84], [24, 92], [32, 91], [40, 75], [48, 34], [64, 24], [80, 18], [96, 10], [112, 4], [128, 2], [144, 2], [160, 5], [176, 5], [192, 4], [208, 7], [224, 8], [240, 11], [256, 14], [264, 14.5], [272, 17], [288, 21], [304, 25], [320, 30], [336, 36], [352, 42], [368, 48], [384, 53], [400, 58], [432, 68], [464, 77], [480, 81], [496, 84], [512, 87], [544, 91], [576, 92], [608, 90], [640, 88], [672, 86], [704, 83], [736, 79], [768, 76], [800, 73], [832, 71], [864, 70], [896, 71], [928, 78], [960, 82], [976, 88], [992, 95], [1008, 104], [1023, 117]],
  S3: [[0, 117], [8, 105], [16, 88], [24, 96], [32, 98], [40, 80], [48, 34], [64, 24], [80, 18], [96, 10], [112, 4], [128, 2], [144, 2], [160, 7], [176, 7], [192, 4], [208, 8], [224, 10], [240, 13], [256, 16], [264, 16.5], [272, 20], [288, 24], [304, 29], [320, 34], [336, 40], [352, 46], [368, 52], [384, 58], [400, 64], [432, 75], [464, 85], [480, 90], [496, 90], [512, 94], [544, 95], [576, 97], [608, 95], [640, 95], [672, 92], [704, 89], [736, 84], [768, 80], [800, 77], [832, 73], [864, 70], [896, 71], [928, 78], [960, 84], [976, 91], [992, 98], [1008, 107], [1023, 117]],
  S4: [[0, 117], [8, 105], [16, 101], [24, 96], [32, 98], [40, 80], [48, 70], [64, 59], [80, 53], [96, 46], [112, 36], [128, 29], [144, 29], [160, 30], [176, 33], [192, 30], [208, 33], [224, 34], [240, 41], [256, 53], [264, 55], [288, 55], [304, 56], [320, 55], [336, 57], [352, 58], [368, 61], [384, 65], [400, 70], [432, 81], [464, 88], [480, 91], [496, 90], [512, 95], [544, 98], [576, 99], [608, 95], [640, 97], [672, 96], [704, 95], [736, 92], [768, 90], [800, 88], [832, 87], [864, 89], [896, 92], [928, 98], [960, 106], [976, 110], [992, 108], [1008, 109], [1023, 117]],
  /** [data] The rim's first row, the same along the texture. */
  RIM: 117,
  /** [data] The pocket: the fill (below S4, above the rim) right of x = left
   * and left of x = right0 + right1 y (a least-squares line through where
   * the black starts down ten columns, x 320-464); 23894 texels, x 36-457,
   * rows 28-116. Its fill: the mean of its 14674 texels with every channel
   * <= 14 (the logo and its glow out). */
  POCKET: { left: 36, right0: 135.6, right1: 2.766, fill: [2, 3, 1] as Rgb },
  /** [data] The green above the lines: least squares with the bands. */
  background: [7, 64.6, 7] as Rgb,
  knots: [0, 32, 64, 128, 192, 256, 320, 384, 448, 512, 640, 768, 896, 960, 1023],
  /** [data] Least squares over the covered texels with the pocket out, with
   * a second-difference smoothness term along the knots (weight 100). */
  bands: [
    { // the outer line
      rb: { a: [17, 25, 26, 26, 26, 24, 21, 19, 19, 19, 20, 21, 21, 19, 13], b: [11, 11, 10, 9, 7, 6, 6, 5, 6, 7, 9, 10, 11, 11, 10] },
      g: { a: [52, 57, 63, 61, 56, 53, 50, 45, 43, 45, 48, 51, 50, 44, 39], b: [-11, -13, -17, -23, -29, -30, -28, -23, -20, -19, -20, -22, -22, -19, -15] },
    },
    { // the gap
      rb: { a: [14, 16, 19, 21, 22, 21, 19, 16, 14, 12, 13, 16, 17, 16, 14], b: [0, 0, -1, -2, -3, -4, -7, -9, -12, -13, -14, -13, -11, -9, -6] },
      g: { a: [44, 39, 37, 35, 35, 35, 34, 32, 29, 29, 30, 33, 34, 34, 33], b: [-2, -2, -3, -4, -5, -6, -8, -11, -13, -14, -14, -13, -11, -10, -9] },
    },
    { // the inner line
      rb: { a: [21, 29, 33, 33, 32, 32, 31, 27, 23, 21, 23, 28, 30, 26, 18], b: [13, 7, 0, -7, -11, -10, -6, -3, -1, -1, -2, -6, -9, -9, -8] },
      g: { a: [54, 51, 45, 40, 38, 39, 45, 44, 40, 37, 40, 46, 48, 46, 37], b: [-12, -19, -26, -30, -30, -26, -15, -5, 0, 3, 3, 1, -2, -1, -1] },
    },
    { // the fill
      rb: { a: [10, 8, 7, 8, 9, 10, 10, 7, 4, 3, 6, 7, 4, 2, 2], b: [-3, -1, 1, 3, 4, 4, 4, 3, 2, -1, -3, -4, -5, -5, -5] },
      g: { a: [49, 33, 20, 13, 11, 14, 21, 28, 26, 25, 31, 38, 39, 31, 20], b: [0, 2, 4, 5, 5, 4, 3, 2, 4, 8, 12, 13, 10, 3, -5] },
    },
    { // the rim
      rb: { a: [8, 7, 6, 6, 6, 5, 5, 5, 5, 2, 2, 2, 1, 1, 1], b: [-1, -1, 0, 0, 0, -3, -5, -6, -6, -5, -4, -4, -3, -2, -1] },
      g: { a: [40, 29, 20, 18, 19, 19, 18, 18, 20, 25, 33, 36, 33, 26, 17], b: [-6, 3, 10, 13, 13, 12, 9, 5, -2, -11, -19, -23, -22, -15, -7] },
    },
  ] as readonly Band[],
} as const;

/** The pocket's top edge, smoothed. by-eye (the owner's call, sheet of
 * slice 1): in the retail file the logo's glow hides where the fill starts
 * (S4) behind the logo; drawn without the logo, S4's steps read as a ragged
 * edge, so the pocket's top is S4 under a Gaussian of POCKET_SMOOTH texels
 * and the pocket fades in over POCKET_FEATHER rows above it. */
export const POCKET_SMOOTH = 24;
export const POCKET_FEATHER = 6;
let pocketTops: Float32Array | null = null;
/** The smoothed pocket top at column x. */
export function pocketTop(x: number): number {
  if (!pocketTops) {
    const S4 = LIVE_HEADER.S4, r = Math.ceil(POCKET_SMOOTH * 3);
    pocketTops = new Float32Array(LIVE_SIZE.Live_header[0]);
    for (let c = 0; c < pocketTops.length; c++) {
      let sum = 0, wsum = 0;
      for (let d = -r; d <= r; d++) {
        const w = Math.exp(-(d * d) / (2 * POCKET_SMOOTH * POCKET_SMOOTH));
        sum += w * curveAt(S4, c + d + 0.5);
        wsum += w;
      }
      pocketTops[c] = sum / wsum;
    }
  }
  return pocketTops[Math.max(0, Math.min(pocketTops.length - 1, x))]!;
}

const inPocketColumns = (cx: number, cy: number) => {
  const P = LIVE_HEADER.POCKET;
  return cx >= P.left && cx <= P.right0 + P.right1 * cy;
};

/** Whether texel (x, y) is in Live_header's pocket. */
export function inHeaderPocket(x: number, y: number): boolean {
  const cx = x + 0.5, cy = y + 0.5;
  return y < LIVE_HEADER.RIM && cy >= pocketTop(x) && inPocketColumns(cx, cy);
}

/** Live_header's RGB at texel (x, y), unrounded. */
export function headerTexel(x: number, y: number): Rgb {
  const H = LIVE_HEADER;
  if (inHeaderPocket(x, y)) return H.POCKET.fill;
  const c = bandsHeader(x, y);
  const cy = y + 0.5, d = pocketTop(x) - cy;
  if (y >= H.RIM || d > POCKET_FEATHER || !inPocketColumns(x + 0.5, cy)) return c;
  const t = 1 - d / POCKET_FEATHER, f = H.POCKET.fill;
  return [c[0] + (f[0] - c[0]) * t, c[1] + (f[1] - c[1]) * t, c[2] + (f[2] - c[2]) * t];
}

function bandsHeader(x: number, y: number): Rgb {
  const H = LIVE_HEADER;
  const cx = x + 0.5;
  const s1 = curveAt(H.S1, cx);
  const s2 = Math.max(s1, curveAt(H.S2, cx));
  const s3 = Math.max(s2, curveAt(H.S3, cx));
  const s4 = Math.max(s3, curveAt(H.S4, cx));
  return bandsTexel([[s1, s2], [s2, s3], [s3, s4], [s4, H.RIM], [H.RIM, 128]], H.bands, H.knots, H.background, x, y);
}

// ------------------------------------------------------------- painting

const TEXEL: Record<LiveTextureName, (x: number, y: number) => Rgb> = {
  button: buttonTexel,
  highlight: highlightTexel,
  LiveChrome: chromeTexel,
  footer: footerTexel,
  Live_header: headerTexel,
};

/** The texture's RGB at texel (x, y), unrounded. */
export function liveTexel(name: LiveTextureName, x: number, y: number): Rgb {
  return TEXEL[name](x, y);
}

/** Paint a texture as RGBA bytes, row 0 first, alpha 255. */
export function paintLive(name: LiveTextureName): Uint8Array {
  const [w, h] = LIVE_SIZE[name];
  const f = TEXEL[name];
  const out = new Uint8Array(w * h * 4);
  for (let y = 0; y < h; y++) {
    for (let x = 0; x < w; x++) {
      const c = f(x, y), i = (y * w + x) * 4;
      out[i] = clamp8(c[0]);
      out[i + 1] = clamp8(c[1]);
      out[i + 2] = clamp8(c[2]);
      out[i + 3] = 255;
    }
  }
  return out;
}

const made = new Map<LiveTextureName, THREE.DataTexture>();

/** The texture painted from numbers, made once and cached. A DataTexture, so
 * no DOM is needed; flipY false (the mesh UVs are Direct3D's, v down);
 * NoColorSpace. Both addresses wrap: materials.cpp sets ADDRESSV WRAP for
 * the modulate setup and never sets ADDRESSU, whose Direct3D default is
 * WRAP (the only other ADDRESSU it sets is WRAP too). */
export function liveTexture(name: LiveTextureName): THREE.Texture {
  const hit = made.get(name);
  if (hit) return hit;
  const [w, h] = LIVE_SIZE[name];
  const t = new THREE.DataTexture(paintLive(name), w, h, THREE.RGBAFormat);
  t.colorSpace = THREE.NoColorSpace;
  t.flipY = false;
  t.magFilter = THREE.LinearFilter;
  t.minFilter = THREE.LinearMipmapLinearFilter;
  t.generateMipmaps = true;
  t.wrapS = t.wrapT = THREE.RepeatWrapping;
  t.needsUpdate = true;
  made.set(name, t);
  return t;
}
