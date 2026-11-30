// The Memory files screen's materials by their retail names
// (docs/live/web/xdash.md, "The Games screen"): the colours and formulas are
// the retail table's (materials_retail.inl, as Theseus documents it;
// THIRD_PARTIES.md), the shaders this project's. Three kinds beyond the
// falloff: a solid colour, a backing (a colour under a mask that clears
// towards its edges) and an icon (a picture under the same kind of mask).

import * as THREE from "three";
import { falloff, type Falloff, MATERIALS, type Rgba } from "./falloff";
import { FLASH, pulse } from "./materials";

const FALLOFFS: Record<string, Falloff> = {
  FlatSurfaces: MATERIALS.flat,
  FlatSurfacesMemory: { side: [243, 255, 107, 192], front: [30, 160, 0, 128] },
  MetaFlatSurfaces: { side: [243, 255, 107, 192], front: [20, 192, 0, 0] },
  SavedGameEgg: { side: [243, 255, 107, 192], front: [20, 192, 0, 0] },
  GameMenuEgg: { side: [243, 255, 107, 192], front: [20, 192, 0, 0] },
  Tubes: MATERIALS.tubes,
  TubesFade: MATERIALS.tubes,
  MemoryHeader: MATERIALS.memoryHeader,
  MemoryHeaderHilite: MATERIALS.memoryHeaderHilite,
  "CellEgg/Parts": MATERIALS.egg,
  "FlatSrfc/PodParts": MATERIALS.podParts,
};

/** The backings: their colour and their mask, `a = clamp((1 - d) * factor,
 * 0, max)` with d the distance from the middle on -1..1. PanelBacking_01's
 * own mask is a texture of the retail's that this project doesn't have: its
 * factor and most are set by eye: dark enough in the middle to hide the
 * rows that scroll up behind the header, clearing over the outer quarter of
 * its shape so it has no hard edge. */
export const BACKINGS: Record<string, { colour: Rgba; factor: number; max: number; square: boolean }> = {
  PanelBacking_01: { colour: [4, 20, 0, 255], factor: 3.5, max: 0.88, square: true },
  DarkenBacking: { colour: [4, 50, 0, 255], factor: 10, max: 0.8, square: false },
};

/** The icons' mask (TitleIcon, SavedGameIcon). */
export const ICON_MASK = { factor: 3, max: 1 } as const;

const VERT = /* glsl */ `
  varying vec3 vLocal;
  varying vec2 vUv;
  void main() {
    vLocal = position;
    vUv = uv;
    gl_Position = projectionMatrix * modelViewMatrix * vec4(position, 1.0);
  }
`;

const SOLID_FRAG = /* glsl */ `
  uniform vec4 colour;
  uniform float fade;
  void main() { gl_FragColor = vec4(colour.rgb, colour.a * fade); }
`;

// The mask on the shape's own extent in x and z (a plate's outline), or on
// its UVs (a disc).
const BACKING_FRAG = /* glsl */ `
  uniform vec4 colour;
  uniform vec4 extent;
  uniform vec3 mask;
  uniform float fade;
  varying vec3 vLocal;
  varying vec2 vUv;
  void main() {
    vec2 uv = extent.z > extent.x ? (vLocal.xz - extent.xy) / (extent.zw - extent.xy) : vUv;
    vec2 p = abs(uv * 2.0 - 1.0);
    float d = mask.z > 0.5 ? max(p.x, p.y) : length(p);
    float a = clamp((1.0 - d) * mask.x, 0.0, mask.y);
    gl_FragColor = vec4(colour.rgb, colour.a * a * fade);
  }
`;

const ICON_FRAG = /* glsl */ `
  uniform sampler2D map;
  uniform float has;
  uniform vec2 mask;
  uniform float fade;
  varying vec2 vUv;
  void main() {
    float a = clamp((1.0 - length(vUv * 2.0 - 1.0)) * mask.x, 0.0, mask.y);
    vec4 c = has > 0.5 ? texture2D(map, vUv) : vec4(4.0 / 255.0, 50.0 / 255.0, 0.0, 0.6);
    gl_FragColor = vec4(c.rgb, c.a * a * fade);
  }
`;

const v4 = (c: Rgba) => new THREE.Vector4(c[0] / 255, c[1] / 255, c[2] / 255, c[3] / 255);
const shader = (frag: string, uniforms: Record<string, THREE.IUniform>) =>
  new THREE.ShaderMaterial({ uniforms: { fade: { value: 1 }, ...uniforms }, vertexShader: VERT, fragmentShader: frag, transparent: true, depthWrite: false, side: THREE.DoubleSide });

export interface FilesMaterials {
  /** The material for a retail name on a shape (whose extent a backing
   * needs), or null for one the screen doesn't draw. */
  get(name: string, geo?: THREE.BufferGeometry): THREE.ShaderMaterial | null;
  /** A picture for an icon (TitleIcon, SavedGameIcon), one material each. */
  icon(picture: THREE.Texture | null): THREE.ShaderMaterial & { picture(t: THREE.Texture | null): void };
  /** The press glow of the A or B pod (EggGlow), clear at rest. */
  glow(which: "A" | "B"): THREE.ShaderMaterial;
  /** Light an A or B pod's glow, fading out over FLASH seconds. */
  flash(which: "A" | "B", seconds: number): void;
  advance(seconds: number): void;
}

export function createFilesMaterials(): FilesMaterials {
  const made = new Map<string, THREE.ShaderMaterial | null>();
  const pulsing: THREE.ShaderMaterial[] = [];
  const clear = () => { const m = falloff(MATERIALS.eggGlow); m.uniforms.fade!.value = 0; return m; };
  const glows = { A: { m: clear(), at: -Infinity }, B: { m: clear(), at: -Infinity } };
  const extentOf = (geo?: THREE.BufferGeometry) => {
    if (!geo || !geo.getAttribute("position") || geo.type === "CircleGeometry") return new THREE.Vector4(0, 0, 0, 0);
    if (!geo.boundingBox) geo.computeBoundingBox();
    const b = geo.boundingBox!;
    return new THREE.Vector4(b.min.x, b.min.z, b.max.x, b.max.z);
  };
  const make = (name: string, geo?: THREE.BufferGeometry): THREE.ShaderMaterial | null => {
    const f = FALLOFFS[name];
    if (f) return falloff({ ...f, twoSided: true });
    const b = BACKINGS[name];
    if (b) return shader(BACKING_FRAG, { colour: { value: v4(b.colour) }, extent: { value: extentOf(geo) }, mask: { value: new THREE.Vector3(b.factor, b.max, b.square ? 1 : 0) } });
    switch (name) {
      case "Black80": return shader(SOLID_FRAG, { colour: { value: v4([0, 0, 0, 204]) } });
      // The pulse sets the front's alpha (64 to 192) each frame.
      case "EggGlowPulse": { const m = falloff({ side: [178, 208, 0, 0], front: [255, 255, 128, 192] }); pulsing.push(m); return m; }
      default: return null;
    }
  };
  return {
    get(name, geo) {
      // A backing's mask runs on its own shape: one material per shape.
      const key = BACKINGS[name] ? `${name}@${geo?.uuid ?? ""}` : name;
      if (!made.has(key)) made.set(key, make(name, geo));
      return made.get(key)!;
    },
    icon(picture) {
      const m = shader(ICON_FRAG, { map: { value: picture }, has: { value: picture ? 1 : 0 }, mask: { value: new THREE.Vector2(ICON_MASK.factor, ICON_MASK.max) } }) as THREE.ShaderMaterial & { picture(t: THREE.Texture | null): void };
      m.picture = (t) => { m.uniforms.map!.value = t; m.uniforms.has!.value = t ? 1 : 0; };
      return m;
    },
    glow: (which) => glows[which].m,
    flash(which, seconds) { glows[which].at = seconds; },
    advance(seconds) {
      const level = pulse(seconds);
      for (const m of pulsing) (m.uniforms.front!.value as THREE.Vector4).w = (level * 128 + 64) / 255;
      for (const g of Object.values(glows)) g.m.uniforms.fade!.value = Math.max(0, 1 - (seconds - g.at) / FLASH);
    },
  };
}
