// Active camouflage in the 3D view (docs/live/web/viewer-effects.md): a unit
// the frames say is camouflaged is drawn nearly clear with a shimmer along
// its edge, its weapon the same, and its tag stays, dimmed, with CAMO after
// the name. The viewer is a spectator's tool, not a player's view.

import * as THREE from "three";
import { addShaderPatch, copyMaterial } from "./players3d";

/** How opaque a unit is, by the frame's `camo`: off, fading, mostly, full. */
export const CAMO_OPACITY = [1, 0.6, 0.3, 0.12] as const;

const SHIMMER_UNIFORMS = "uniform float camoTime;";
/** A fresnel edge at 0.3, broken up by a hash noise that scrolls up it. */
const SHIMMER = `{
  float camoRim = pow(1.0 - saturate(dot(normalize(normal), normalize(vViewPosition))), 2.5);
  vec2 camoCell = floor(vViewPosition.xy * 24.0 + vec2(0.0, camoTime * 6.0));
  float camoNoise = fract(sin(dot(camoCell, vec2(12.9898, 78.233))) * 43758.5453);
  float camoGlow = 0.3 * camoRim * (0.4 + 0.6 * camoNoise);
  outgoingLight += vec3(0.62, 0.82, 1.0) * camoGlow;
  diffuseColor.a = min(1.0, diffuseColor.a + camoGlow);
}`;

/** A mesh as it was, and the level it is drawn at. */
interface Worn { level: number; material: THREE.Material | THREE.Material[]; castShadow: boolean }

/** The camouflage of a scene's units. Models share their materials, so a
 *  unit under it wears copies, one a material and level. */
export class Camouflage {
  private copies = new Map<THREE.Material, THREE.Material[]>();
  private worn = new WeakMap<THREE.Mesh, Worn>();
  private units = new Set<THREE.Object3D>();
  private time = { value: 0 };

  /** Draws `unit`, and all it holds, at `level`. True when that changed
   *  anything. A mesh added to a unit under camouflage (a drawn weapon)
   *  gets it on the next call. */
  wear(unit: THREE.Object3D, level: number): boolean {
    const l = Math.max(0, Math.min(3, Math.trunc(level) || 0));
    if (!l && !this.units.has(unit)) return false;
    let changed = false;
    unit.traverse((o) => {
      const mesh = o as THREE.Mesh;
      if (!mesh.isMesh) return;
      const was = this.worn.get(mesh);
      if ((was?.level ?? 0) === l) return;
      changed = true;
      const own = was ?? { level: 0, material: mesh.material, castShadow: mesh.castShadow };
      if (l) {
        mesh.material = Array.isArray(own.material) ? own.material.map((m) => this.copy(m, l)) : this.copy(own.material, l);
        mesh.castShadow = false;
        this.worn.set(mesh, { ...own, level: l });
      } else {
        mesh.material = own.material;
        mesh.castShadow = own.castShadow;
        this.worn.delete(mesh);
      }
    });
    if (l) this.units.add(unit); else this.units.delete(unit);
    return changed;
  }

  /** Moves the shimmer on; true while there is one to draw. */
  animate(now: number, still: boolean): boolean {
    if (still || !this.units.size) return false;
    // A short loop: a shader's float loses its fraction in a long session.
    this.time.value = (now / 1000) % 64;
    return true;
  }

  dispose(): void {
    for (const set of this.copies.values()) for (const m of set) m?.dispose();
    this.copies.clear();
    this.units.clear();
  }

  private copy(src: THREE.Material, level: number): THREE.Material {
    let set = this.copies.get(src);
    if (!set) { set = []; this.copies.set(src, set); }
    return set[level] ??= this.make(src, CAMO_OPACITY[level]!);
  }

  private make(src: THREE.Material, opacity: number): THREE.Material {
    const out = copyMaterial(src);
    // A decal scales what is behind it, whatever its opacity.
    if (out.blending === THREE.CustomBlending) { out.visible = false; return out; }
    out.transparent = true;
    out.depthWrite = false;
    out.opacity = src.opacity * opacity;
    out.alphaTest = src.alphaTest * opacity;
    if ((out as THREE.MeshStandardMaterial).isMeshStandardMaterial) addShaderPatch(out, "h2-camo", (shader) => {
      shader.uniforms.camoTime = this.time;
      shader.fragmentShader = shader.fragmentShader
        .replace("#include <common>", "#include <common>\n" + SHIMMER_UNIFORMS)
        .replace("#include <opaque_fragment>", SHIMMER + "\n#include <opaque_fragment>");
    });
    return out;
  }
}

/** Marks a unit's tag; true when its size may have changed. */
export function tagCamo(tag: HTMLElement, name: HTMLElement, on: boolean): boolean {
  if (tag.classList.contains("v3-tag--camo") === on) return false;
  tag.classList.toggle("v3-tag--camo", on);
  if (on) {
    const mark = document.createElement("em");
    mark.className = "v3-camo";
    mark.textContent = "CAMO";
    mark.title = "Under active camouflage";
    name.after(mark);
  } else tag.querySelector(".v3-camo")?.remove();
  return true;
}
