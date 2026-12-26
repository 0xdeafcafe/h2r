// GameHilite's painted textures against the numbers measured on the retail
// files (docs/live/web/notes/2026-11-30-gamehilite-textures.md): each to
// within 2 levels.
import { describe, expect, test } from "bun:test";
import { HILITE_H, HILITE_W, paintGameHilite, paintOutline } from "../src/xdash/hiliteTextures";
import { knotLine, partGeometry } from "../src/xdash/parts";

type Rgb = [number, number, number];
const at = (px: Uint8Array, x: number, y: number): Rgb => {
  const i = (y * HILITE_W + x) * 4;
  return [px[i]!, px[i + 1]!, px[i + 2]!];
};
const mean = (px: Uint8Array, xs: [number, number], ys: [number, number]): Rgb => {
  const s: Rgb = [0, 0, 0];
  let n = 0;
  for (let y = ys[0]; y <= ys[1]; y++) for (let x = xs[0]; x <= xs[1]; x++, n++) at(px, x, y).forEach((v, k) => (s[k]! += v));
  return s.map((v) => v / n) as Rgb;
};
const near = (got: Rgb, want: Rgb, what: string) => {
  for (let k = 0; k < 3; k++) expect({ what, k, off: Math.abs(got[k]! - want[k]!) <= 2 }).toEqual({ what, k, off: true });
};

describe("GameHilite_01", () => {
  const px = paintGameHilite();
  test("is 512 x 64 and opaque", () => {
    expect(px.length).toBe(HILITE_W * HILITE_H * 4);
    for (let i = 3; i < px.length; i += 4) if (px[i] !== 255) throw new Error(`alpha ${px[i]} at ${i}`);
  });
  test("fill: the middle", () => near(mean(px, [64, 447], [28, 35]), [95, 114, 0], "middle"));
  test("line: the top and bottom edges, and the row profile between", () => {
    near(mean(px, [64, 447], [0, 0]), [164, 190, 0], "row 0");
    near(mean(px, [64, 447], [62, 62]), [163, 190, 0], "row 62");
    // Green down the measured rows (mean over columns 64-447).
    const rows: Record<number, number> = { 4: 174, 8: 157, 12: 142, 16: 130, 20: 122, 24: 117, 40: 119, 44: 125, 48: 136, 52: 149, 56: 165, 60: 180 };
    for (const [y, g] of Object.entries(rows)) expect({ y, off: Math.abs(mean(px, [64, 447], [+y, +y])[1] - g) <= 2 }).toEqual({ y, off: true });
  });
  test("cuts: the plateaus beyond the top right and bottom left cuts", () => {
    near(at(px, 505, 10), [177, 207, 0], "top right");
    near(at(px, 500, 20), [177, 207, 0], "top right");
    near(at(px, 5, 50), [177, 207, 0], "bottom left");
    // Where they start: row 3 at 482, row 30 at 509; they end at 5 on row
    // 41 and 11 on row 52.
    expect(at(px, 476, 3)[1]).toBeLessThan(205);
    expect(at(px, 483, 3)[1]).toBe(207);
    expect(at(px, 506, 30)[1]).toBeLessThan(205);
    expect(at(px, 510, 30)[1]).toBe(207);
    expect(at(px, 5, 41)[1]).toBe(207);
    expect(at(px, 8, 41)[1]).toBeLessThan(205);
    expect(at(px, 11, 52)[1]).toBe(207);
    expect(at(px, 16, 52)[1]).toBeLessThan(205);
    // None by the top left or bottom right corners.
    expect(at(px, 4, 4)[1]).toBeLessThan(205);
    expect(at(px, 506, 58)[1]).toBeLessThan(205);
  });
});

describe("outline", () => {
  const px = paintOutline();
  test("fill", () => {
    near(mean(px, [100, 400], [20, 40]), [5, 34, 0], "middle");
    near(at(px, 256, 0), [5, 34, 0], "no line along the top");
    near(at(px, 0, 20), [5, 34, 0], "no line along the left end");
    near(at(px, 511, 2), [5, 34, 0], "beyond the top right cut");
  });
  test("line: four texels along the bottom and up the right side", () => {
    near(mean(px, [100, 400], [59, 60]), [80, 124, 32], "bottom core");
    near(mean(px, [100, 400], [58, 58]), [43, 79, 16], "bottom, inner shoulder");
    near(mean(px, [100, 400], [61, 61]), [40, 72, 16], "bottom, outer shoulder");
    near(mean(px, [100, 400], [56, 57]), [8, 36, 0], "bottom, halo");
    near(mean(px, [100, 400], [62, 63]), [0, 20, 0], "under the line");
    near(mean(px, [507, 508], [30, 50]), [80, 124, 32], "right core");
    near(mean(px, [510, 511], [30, 50]), [0, 20, 0], "right of the line");
    // The right side starts below the cut: no line at row 20.
    expect(at(px, 507, 20)[1]).toBeLessThanOrEqual(38);
  });
  test("cuts: 45 degrees at the top right and bottom left", () => {
    for (const [x, y] of [[490, 10], [491, 10], [494, 14], [495, 14], [6, 40], [7, 40], [12, 46], [13, 46]] as const) near(at(px, x, y), [82, 129, 32], `cut at ${x}, ${y}`);
  });
});

describe("the main menu bars' UVs", () => {
  test("u and v follow the retail mesh's", () => {
    const u: [number, number][] = [[3.142, 0.0098], [-1.384, 0.1302], [-7.291, 0.2874], [-12.43, 0.4243], [-43.59, 0.9573], [-44.61, 0.9844]];
    const knots = [[3.142, 0.0098], [-13.26, 0.4463], [-43.63, 0.9584], [-44.71, 0.9871]] as const;
    for (const [x, want] of u) expect(Math.abs(knotLine(knots, x) - want)).toBeLessThan(0.002);
    const g = partGeometry("games_metapanel")!;
    const pos = g.attributes.position!, uv = g.attributes.uv!;
    for (let i = 0; i < pos.count; i++) {
      expect(Math.abs(uv.getY(i) - (1.3616 + 0.149107 * pos.getZ(i)))).toBeLessThan(1e-5);
      expect(uv.getX(i)).toBeGreaterThan(0);
      expect(uv.getX(i)).toBeLessThan(1);
    }
  });
});
