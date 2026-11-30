// A render target the browser refused steps down (fitTarget.ts, `fallback`).

import { describe, expect, test } from "bun:test";
import { fallback } from "../../src/halo2/fitTarget";

describe("fallback", () => {
  test("first it gives up its multisampling, at the same size", () => {
    expect(fallback(3456, 2592, 4)).toEqual([3456, 2592, 0]);
  });
  test("then it halves", () => {
    expect(fallback(3456, 2592, 0)).toEqual([1728, 1296, 0]);
    expect(fallback(3, 1, 0)).toEqual([1, 1, 0]);
  });
  test("at one pixel there is nothing left to try", () => {
    expect(fallback(1, 1, 0)).toBeNull();
  });
});
