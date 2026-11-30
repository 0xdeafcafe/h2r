// The Live Today textures painted from numbers against region means measured
// on the decoded retail files (docs/live/web/notes/2026-11-30-live-today.md).
// Each mean within 3 levels: the fits are least squares, so a region's mean
// sits on the measured one up to the fit's bias; 3 levels is under one step
// of DXT1's 5-bit red and blue (8 levels) and a step and a half of its
// 6-bit green.
import { describe, expect, test } from "bun:test";
import * as THREE from "three";
import { LIVE_HEADER, LIVE_SIZE, inHeaderPocket, liveTexture, paintLive, type LiveTextureName } from "../src/xdash/liveTextures";

type Rgb = [number, number, number];

/** [data] Measured: the mean RGB of the decoded texture over columns xs and
 * rows ys (inclusive), from xpr.py's decode(). */
const MEASURED: [LiveTextureName, string, [number, number], [number, number], Rgb][] = [
  ["button", "gloss", [128, 224], [4, 9], [63.2, 96.4, 63.1]],
  ["button", "gloss, top", [32, 224], [2, 3], [68.7, 93.8, 68.3]],
  ["button", "body", [32, 224], [17, 27], [9.1, 55.8, 8.6]],
  ["button", "body, far end", [246, 250], [18, 27], [4.5, 36.9, 4.5]],
  ["button", "row 0", [32, 224], [0, 0], [16, 47.2, 16]],
  ["button", "rows 30-31", [32, 224], [30, 31], [8, 47.6, 7.5]],
  ["highlight", "rows 16-18", [32, 224], [16, 18], [223.9, 176, 67.8]],
  ["highlight", "rows 8-11", [32, 224], [8, 11], [187.4, 153, 81.5]],
  ["highlight", "row 0", [32, 224], [0, 0], [103.3, 77.3, 40.8]],
  ["highlight", "row 31", [32, 224], [31, 31], [123, 80, 24]],
  ["highlight", "left end", [4, 8], [8, 20], [122.5, 92.1, 47.4]],
  ["LiveChrome", "the highlight", [56, 80], [40, 70], [255, 255, 255]],
  ["LiveChrome", "lower left", [32, 96], [176, 208], [82.9, 83.2, 84.8]],
  ["footer", "green below the blade", [150, 350], [55, 63], [8.2, 65, 5.4]],
  ["footer", "upper band, right", [400, 440], [6, 24], [57.5, 66.8, 57.3]],
  ["footer", "upper band, middle", [160, 240], [22, 26], [37.6, 55.1, 36.4]],
  ["footer", "lower band, right", [400, 440], [36, 48], [49.2, 56.8, 48.9]],
  ["footer", "lower band, left", [120, 200], [38, 48], [17, 42.6, 15.4]],
  ["Live_header", "green above the lines", [500, 1000], [10, 50], [8.1, 65, 5.4]],
  ["Live_header", "the pocket, under the logo", [300, 330], [100, 112], [0, 2, 0]],
  ["Live_header", "the fill, right", [700, 900], [100, 112], [5.9, 40.1, 5.9]],
  ["Live_header", "the rim", [500, 1000], [120, 123], [2, 35, 1.9]],
];

const painted = new Map<LiveTextureName, Uint8Array>();
const paint = (name: LiveTextureName) => {
  let px = painted.get(name);
  if (!px) painted.set(name, (px = paintLive(name)));
  return px;
};
const mean = (name: LiveTextureName, xs: [number, number], ys: [number, number]): Rgb => {
  const [w] = LIVE_SIZE[name];
  const px = paint(name);
  const s: Rgb = [0, 0, 0];
  let n = 0;
  for (let y = ys[0]; y <= ys[1]; y++) for (let x = xs[0]; x <= xs[1]; x++, n++) for (let k = 0; k < 3; k++) s[k] = s[k]! + px[(y * w + x) * 4 + k]!;
  return s.map((v) => v / n) as Rgb;
};

describe("Live Today textures", () => {
  for (const name of Object.keys(LIVE_SIZE) as LiveTextureName[]) {
    test(`${name} is ${LIVE_SIZE[name].join(" x ")} and opaque`, () => {
      const [w, h] = LIVE_SIZE[name];
      const px = paint(name);
      expect(px.length).toBe(w * h * 4);
      for (let i = 3; i < px.length; i += 4) if (px[i] !== 255) throw new Error(`alpha ${px[i]} at ${i}`);
    });
  }

  for (const [name, what, xs, ys, want] of MEASURED) {
    test(`${name}: ${what} within 3 levels`, () => {
      const got = mean(name, xs, ys);
      for (let k = 0; k < 3; k++) expect({ what, k, off: Math.abs(got[k]! - want[k]!) <= 3 }).toEqual({ what, k, off: true });
    });
  }

  test("Live_header: the pocket is its own flat dark, no logo", () => {
    const [w, h] = LIVE_SIZE.Live_header;
    const px = paint("Live_header");
    const fill = LIVE_HEADER.POCKET.fill;
    let n = 0;
    for (let y = 0; y < h; y++) for (let x = 0; x < w; x++) {
      if (!inHeaderPocket(x, y)) continue;
      n++;
      const i = (y * w + x) * 4;
      if (px[i] !== fill[0] || px[i + 1] !== fill[1] || px[i + 2] !== fill[2]) throw new Error(`pocket texel ${x},${y} is ${px[i]},${px[i + 1]},${px[i + 2]}`);
    }
    // The pocket measured 23894 texels, x 36-457, rows 28-116 [data]; its
    // top is S4 smoothed (by-eye), which moves it by a few hundred.
    expect(Math.abs(n - 23894)).toBeLessThan(1500);
  });

  test("liveTexture: one cached DataTexture each, no DOM needed", () => {
    const t = liveTexture("button");
    expect(t).toBe(liveTexture("button"));
    expect(t).toBeInstanceOf(THREE.DataTexture);
    const image = (t as THREE.DataTexture).image as { width: number; height: number };
    expect([image.width, image.height]).toEqual([256, 32]);
    expect(t.flipY).toBe(false);
    expect(t.colorSpace).toBe(THREE.NoColorSpace);
    expect([t.wrapS, t.wrapT]).toEqual([THREE.RepeatWrapping, THREE.RepeatWrapping]);
  });
});
