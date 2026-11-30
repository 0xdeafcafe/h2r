// The cell wall's net against the retail numbers
// (docs/live/web/notes/2026-11-30-xdash-wall-net.md): the mesh's tiling, the
// texture's line share, and the 480-line picture its lines are filtered at.
import { describe, expect, test } from "bun:test";
import { RETAIL_PICTURE, WALL, retailPixel } from "../src/xdash/wall";

describe("the wall's net", () => {
  test("tiles as cellwall.xm: 48 round, 24 pole to pole", () => {
    expect(WALL.tiles).toEqual([48, 24]);
  });

  test("lines cover the texture's share of the tile (mean alpha 0.145 over 5.4 tile widths)", () => {
    expect(WALL.line * 5.4).toBeCloseTo(0.145, 2);
  });

  test("one retail line is one pixel at 480 lines through the viewpoint's lens", () => {
    expect(retailPixel(480, RETAIL_PICTURE.fov)).toBeCloseTo(1, 6);
    expect(retailPixel(1884, RETAIL_PICTURE.fov)).toBeCloseTo(1884 / 480, 6);
  });

  test("a taller view (wider lens) packs more retail lines into the picture", () => {
    const tall = 2 * Math.atan(Math.tan(RETAIL_PICTURE.fov / 2) * 1.5);
    expect(retailPixel(1440, tall)).toBeCloseTo(1440 / 480 / 1.5, 6);
  });

  test("never under one of our pixels", () => {
    expect(retailPixel(240, RETAIL_PICTURE.fov)).toBe(1);
  });
});
