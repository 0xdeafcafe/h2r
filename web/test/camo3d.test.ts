// Active camouflage on the 3D view's units (viewer/camo3d.ts).
import { describe, expect, test } from "bun:test";
import * as THREE from "three";
import { CAMO_OPACITY, Camouflage } from "../src/viewer/camo3d";
import { CC_FRAGMENT, changeColourMaterial } from "../src/viewer/players3d";

const compile = (m: THREE.Material) => {
  const shader = { uniforms: {}, vertexShader: "", fragmentShader: THREE.ShaderLib.standard.fragmentShader } as unknown as THREE.WebGLProgramParametersWithUniforms;
  m.onBeforeCompile(shader, null as unknown as THREE.WebGLRenderer);
  return shader;
};

function unit() {
  const shared = new THREE.MeshStandardMaterial({ opacity: 0.8 });
  const body = new THREE.Mesh(new THREE.BoxGeometry(), shared);
  body.castShadow = true;
  const group = new THREE.Group();
  group.add(body);
  return { group, body, shared };
}

describe("camouflage", () => {
  test("a unit goes clear with its weapon and comes back as it was", () => {
    const camo = new Camouflage(), a = unit();
    expect(camo.wear(a.group, 0)).toBe(false);
    expect(camo.wear(a.group, 3)).toBe(true);
    expect(camo.wear(a.group, 3)).toBe(false);
    const worn = a.body.material as THREE.Material;
    expect(worn).not.toBe(a.shared);
    expect(worn.opacity).toBeCloseTo(0.8 * CAMO_OPACITY[3]);
    expect([worn.transparent, worn.depthWrite, a.body.castShadow]).toEqual([true, false, false]);
    expect(a.shared.opacity).toBe(0.8);
    // A weapon drawn while it is on.
    const gun = new THREE.Mesh(new THREE.BoxGeometry(), new THREE.MeshStandardMaterial());
    a.body.add(gun);
    expect(camo.wear(a.group, 3)).toBe(true);
    expect((gun.material as THREE.Material).opacity).toBeCloseTo(CAMO_OPACITY[3]);
    // Fading out steps through the levels, from the unit's own material each time.
    expect(camo.wear(a.group, 1)).toBe(true);
    expect((a.body.material as THREE.Material).opacity).toBeCloseTo(0.8 * CAMO_OPACITY[1]);
    expect(camo.wear(a.group, 0)).toBe(true);
    expect(a.body.material).toBe(a.shared);
    expect(a.body.castShadow).toBe(true);
    expect(camo.animate(1000, false)).toBe(false);
  });

  test("units that share a material share its copy, and nobody else changes", () => {
    const camo = new Camouflage(), a = unit(), b = unit(), c = unit();
    b.body.material = c.body.material = a.shared;
    camo.wear(a.group, 2);
    camo.wear(b.group, 2);
    expect(b.body.material).toBe(a.body.material);
    expect(c.body.material).toBe(a.shared);
  });

  test("the shimmer is in the shader, after the player's own colours, and still when asked", () => {
    const camo = new Camouflage(), a = unit();
    a.body.material = changeColourMaterial(new THREE.MeshStandardMaterial({ map: new THREE.Texture() }), new THREE.Texture(), [1, 0, 0]) as THREE.MeshStandardMaterial;
    camo.wear(a.group, 3);
    const shader = compile(a.body.material);
    expect(shader.fragmentShader).toContain(CC_FRAGMENT);
    expect(shader.fragmentShader).toMatch(/camoRim[\s\S]*#include <opaque_fragment>/);
    const time = shader.uniforms.camoTime as { value: number };
    expect(camo.animate(2000, true)).toBe(false);
    expect(time.value).toBe(0);
    expect(camo.animate(2000, false)).toBe(true);
    expect(time.value).toBe(2);
  });
});
