import { expect, test } from "bun:test";
import { pathD, rng, street } from "../src/skyline";
import { step } from "../src/nav";

test("the street is the same every time", () => {
  expect(street(1602, 1600, 560)).toEqual(street(1602, 1600, 560));
});

test("houses fill the width, stand on the ground and stay above it", () => {
  const s = street(1602, 1600, 560);
  expect(s[0]!.x).toBeLessThanOrEqual(0);
  const last = s[s.length - 1]!;
  expect(last.x + last.w).toBeGreaterThanOrEqual(1600);
  for (const h of s) {
    expect(h.outline[0]).toEqual([h.x, 560]);
    expect(h.outline[h.outline.length - 1]).toEqual([h.x + h.w, 560]);
    for (const [, y] of h.outline) expect(y).toBeLessThanOrEqual(560);
    for (const w of h.windows) expect(w.y + w.h).toBeLessThanOrEqual(560);
  }
});

test("every gable kind turns up", () => {
  const kinds = new Set(street(1602, 6000, 560).map((h) => h.gable));
  expect(kinds.size).toBe(5);
});

test("rng is in [0, 1)", () => {
  const r = rng(1);
  for (let i = 0; i < 1000; i++) { const v = r(); expect(v >= 0 && v < 1).toBe(true); }
});

test("pathD closes the polygon", () => {
  expect(pathD([[0, 0], [1, 2]])).toBe("M0.0 0.0L1.0 2.0Z");
});

test("menu steps skip disabled items and wrap", () => {
  const items = [{}, { disabled: true }, {}];
  expect(step(items, 0, 1)).toBe(2);
  expect(step(items, 2, 1)).toBe(0);
  expect(step(items, 0, -1)).toBe(2);
  expect(step([{ disabled: true }], 0, 1)).toBe(0);
});
