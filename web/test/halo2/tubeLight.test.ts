import { describe, expect, test } from "bun:test";
import { meanLight } from "../../src/halo2/tubeLight";

describe("meanLight", () => {
  const out = { r: 0, g: 0, b: 0 };

  test("white is one and black is nought, in each channel", () => {
    meanLight(new Uint8Array([255, 0, 255, 255]), out);
    expect(out).toEqual({ r: 1, g: 0, b: 1 });
  });

  test("the bytes are curved: the mean is of the light, not of the bytes", () => {
    // One white texel and one black: half the light, though the bytes' mean would read darker once decoded.
    meanLight(new Uint8Array([255, 255, 255, 255, 0, 0, 0, 255]), out);
    expect(out.r).toBeCloseTo(0.5, 6);
    // A mid byte is far darker than half the light.
    meanLight(new Uint8Array([128, 128, 128, 255]), out);
    expect(out.g).toBeCloseTo((128 / 255) ** 2.2, 6);
    expect(out.g).toBeLessThan(0.25);
  });

  test("a green picture lights green", () => {
    meanLight(new Uint8Array([40, 200, 20, 255, 60, 220, 30, 255]), out);
    expect(out.g).toBeGreaterThan(out.r * 5);
    expect(out.g).toBeGreaterThan(out.b * 5);
  });
});
