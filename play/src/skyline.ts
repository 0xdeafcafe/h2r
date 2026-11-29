// The game screen's backdrop: an Amsterdam canal at night, drawn from
// shapes made here. A row of narrow canal houses with step, neck, bell and
// spout gables, a church spire, a humpback bridge, all mirrored in the
// water. Seeded, so every visit draws the same street. Pure geometry, so
// test/skyline.test.ts checks it without a browser.

export type Gable = "step" | "neck" | "bell" | "spout" | "cornice";

export interface House {
  x: number;
  w: number;
  /** Height of the walls, up to where the gable starts. */
  h: number;
  gable: Gable;
  /** The outline from bottom left, clockwise, ending bottom right. */
  outline: [number, number][];
  windows: { x: number; y: number; w: number; h: number; lit: boolean }[];
  /** The hoisting beam's hook under the top: every canal house has one. */
  hook: [number, number];
  shade: number;
}

/** mulberry32: small, fast and the same everywhere. */
export function rng(seed: number): () => number {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = a;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

const GABLES: Gable[] = ["step", "neck", "bell", "spout", "cornice"];

function gableTop(g: Gable, x: number, w: number, top: number, r: () => number): [number, number][] {
  const mid = x + w / 2;
  switch (g) {
    case "step": {
      const steps = 3 + Math.floor(r() * 2), sw = w / (2 * steps + 1), sh = w * 0.16;
      const pts: [number, number][] = [];
      for (let i = 0; i < steps; i++) pts.push([x + i * sw, top - i * sh], [x + i * sw, top - (i + 1) * sh]);
      pts.push([x + steps * sw, top - steps * sh - sh * 0.6], [x + (steps + 1) * sw, top - steps * sh - sh * 0.6]);
      for (let i = steps - 1; i >= 0; i--) pts.push([x + w - i * sw, top - (i + 1) * sh], [x + w - i * sw, top - i * sh]);
      return pts;
    }
    case "neck": {
      const nw = w * 0.36, nh = w * 0.9;
      return [[x, top], [x + w * 0.12, top - w * 0.12], [mid - nw / 2, top - w * 0.2], [mid - nw / 2, top - nh],
        [mid, top - nh - w * 0.14], [mid + nw / 2, top - nh], [mid + nw / 2, top - w * 0.2], [x + w * 0.88, top - w * 0.12], [x + w, top]];
    }
    case "bell": {
      const pts: [number, number][] = [];
      for (let i = 0; i <= 12; i++) {
        const t = i / 12, px = x + t * w;
        const bell = Math.pow(Math.sin(Math.PI * t), 0.7) * w * 0.85;
        pts.push([px, top - bell]);
      }
      return pts;
    }
    case "spout":
      return [[x, top], [x + w * 0.2, top - w * 0.45], [mid - w * 0.12, top - w * 0.45], [mid, top - w * 0.95],
        [mid + w * 0.12, top - w * 0.45], [x + w * 0.8, top - w * 0.45], [x + w, top]];
    case "cornice":
      return [[x - w * 0.04, top], [x - w * 0.04, top - w * 0.12], [x + w * 1.04, top - w * 0.12], [x + w * 1.04, top]];
  }
}

/** A street of houses filling `width`, standing on y = `ground`. */
export function street(seed: number, width: number, ground: number): House[] {
  const r = rng(seed);
  const out: House[] = [];
  let x = -10;
  while (x < width + 10) {
    const w = 46 + Math.floor(r() * 34);
    const floors = 3 + Math.floor(r() * 3);
    const fh = 34 + Math.floor(r() * 6);
    const h = floors * fh + 18;
    const top = ground - h;
    const gable = GABLES[Math.floor(r() * GABLES.length)]!;
    const roof = gableTop(gable, x, w, top, r);
    const outline: [number, number][] = [[x, ground], ...roof, [x + w, ground]];
    const cols = w > 64 ? 3 : 2;
    const ww = (w - 12 - (cols - 1) * 7) / cols;
    const windows: House["windows"] = [];
    for (let f = 0; f < floors; f++) {
      for (let c = 0; c < cols; c++) {
        windows.push({ x: x + 6 + c * (ww + 7), y: ground - (f + 1) * fh + 6, w: ww, h: fh - 14, lit: r() < 0.42 });
      }
    }
    const hookY = Math.min(...roof.map((p) => p[1])) + w * 0.18;
    out.push({ x, w, h, gable, outline, windows, hook: [x + w / 2, hookY], shade: r() });
    x += w + (r() < 0.15 ? 0 : 1);
  }
  return out;
}

/** An SVG path's `d` for a closed polygon. */
export const pathD = (pts: readonly [number, number][]) =>
  pts.map(([x, y], i) => `${i ? "L" : "M"}${x.toFixed(1)} ${y.toFixed(1)}`).join("") + "Z";
