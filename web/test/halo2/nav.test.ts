import { expect, test } from "bun:test";
import { step } from "../../src/halo2/nav";

test("menu steps skip disabled items and wrap", () => {
  const items = [{}, { disabled: true }, {}];
  expect(step(items, 0, 1)).toBe(2);
  expect(step(items, 2, 1)).toBe(0);
  expect(step(items, 0, -1)).toBe(2);
  expect(step([{ disabled: true }], 0, 1)).toBe(0);
});
