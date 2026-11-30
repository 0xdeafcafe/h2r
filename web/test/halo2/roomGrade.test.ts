import { expect, test } from "bun:test";
import * as THREE from "three";
import { LOOK, lookAt, roomToneMapping } from "../../src/halo2/roomGrade";

test("the look darkens and never turns back", () => {
  for (let i = 1; i < LOOK.length; i++) expect(LOOK[i]!).toBeGreaterThan(LOOK[i - 1]!);
  expect(lookAt(0.6)).toBeLessThan(0.6);
  expect(lookAt(-1)).toBe(LOOK[0]!);
  expect(lookAt(2)).toBe(LOOK[LOOK.length - 1]!);
  expect(lookAt(0.5125)).toBeCloseTo((LOOK[20]! + LOOK[21]!) / 2, 6);
});

test("three's shader still has the places the look goes", () => {
  expect(roomToneMapping()).toBe(THREE.CustomToneMapping);
  const chunk = THREE.ShaderChunk.tonemapping_pars_fragment;
  expect(chunk.match(/vec3 CustomToneMapping\(/g)?.length).toBe(1);
  expect(chunk).toContain("roomLook( color.r )");
  // A second room on the page asks again and gets the same answer.
  expect(roomToneMapping()).toBe(THREE.CustomToneMapping);
  expect(THREE.ShaderChunk.tonemapping_pars_fragment).toBe(chunk);
});
