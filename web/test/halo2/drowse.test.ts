// The room drifts off when left alone (crtAudio.ts, `drowse`).

import { describe, expect, test } from "bun:test";
import { SOUND, drowse } from "../../src/halo2/crtAudio";

describe("drowse", () => {
  const { after, over } = SOUND.drowse;

  test("full level until the room has been left alone a while", () => {
    expect(drowse(0)).toBe(1);
    expect(drowse(after)).toBe(1);
  });

  test("halfway through the fade it is at half", () => {
    expect(drowse(after + over / 2)).toBeCloseTo(0.5, 6);
  });

  test("it only ever falls, and ends silent", () => {
    let last = 1;
    for (let t = after; t <= after + over; t += 15) {
      const f = drowse(t);
      expect(f).toBeLessThanOrEqual(last);
      last = f;
    }
    expect(drowse(after + over)).toBe(0);
    expect(drowse(after + over * 4)).toBe(0);
  });

  test("it starts gently: the first minute of the fade loses under 2%", () => {
    expect(drowse(after + 60)).toBeGreaterThan(0.98);
  });
});
