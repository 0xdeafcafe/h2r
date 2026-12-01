// The Memory files screen's materials by their retail names
// (docs/live/web/xdash/games.md, "The Games screen"): the colours and formulas are
// the retail table's (materials_retail.inl, as Theseus documents it;
// THIRD_PARTIES.md), the shaders this project's. Three kinds beyond the
// falloff: a solid colour, a backing (a colour under a mask: round, or the
// retail mask texture's measured polygon and feather) and an icon (a
// picture under a round mask).

import * as THREE from "three";
import { falloff, type Falloff, MATERIALS, type Rgba } from "./falloff";
import { FEATHER_HALF, type Mask, MASK_POINTS, MASKS } from "./filesMasks";
import { FLASH, HOVER, pulse } from "./materials";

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
  // The CD player's (materials_retail.inl:135, 132): GameEgg is CellEgg/Parts'
  // numbers. Cell_Light, the CD player's and the Settings home's pod arms
  // (settings3.xip S_Home_Arm_01..06), has FlatSrfc/PodParts' [data]
  // (materials_retail.inl:132).
  GameEgg: MATERIALS.egg,
  Cell_Light: MATERIALS.podParts,
};

/** The backings: their colour and their mask. A round mask is `a =
 * clamp((1 - d) * factor, 0, max)` with d the distance from the middle on
 * -1..1 (DarkenBacking's MATINFO_RADIAL_EDGE_ALPHA). A mask backing takes its
 * shape from the mesh's own mask texture, carried as numbers in MASKS
 * (filesMasks.ts): the colour's alpha times the mask's
 * (materials.cpp CBackingMatInfo::Setup). */
export type Backing = { colour: Rgba } & ({ kind: "round"; factor: number; max: number } | { kind: "mask" });
export const BACKINGS: Record<string, Backing> = {
  PanelBacking_01: { colour: [4, 20, 0, 255], kind: "mask" },
  // The keyboard's panel back: black at 255 under keyboard_alpha [data] (mat:153).
  PanelBacking_02: { colour: [0, 0, 0, 255], kind: "mask" },
  // The account List's panel back: 4,20,0 at 240 under panel_select [data] (mat:154).
  PanelBacking_03: { colour: [4, 20, 0, 240], kind: "mask" },
  DarkenBacking: { colour: [4, 50, 0, 255], kind: "round", factor: 10, max: 0.8 },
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

// The round mask on the shape's own extent in x and z (a plate's outline),
// or on its UVs (a disc).
const BACKING_FRAG = /* glsl */ `
  uniform vec4 colour;
  uniform vec4 extent;
  uniform vec2 mask;
  uniform float fade;
  varying vec3 vLocal;
  varying vec2 vUv;
  void main() {
    vec2 uv = extent.z > extent.x ? (vLocal.xz - extent.xy) / (extent.zw - extent.xy) : vUv;
    float a = clamp((1.0 - length(uv * 2.0 - 1.0)) * mask.x, 0.0, mask.y);
    gl_FragColor = vec4(colour.rgb, colour.a * a * fade);
  }
`;

// A mask backing: the polygon's signed distance in units of each edge's
// feather (the least over the edges), through a smoothstep, times the peak.
// maskAlpha in filesMasks.ts is the same sum.
const MASK_FRAG = /* glsl */ `
  #define POINTS ${MASK_POINTS}
  uniform vec4 colour;
  uniform vec2 poly[POINTS];
  uniform float feather[POINTS];
  uniform int count;
  uniform float peak;
  uniform float fade;
  varying vec3 vLocal;
  void main() {
    vec2 q = vLocal.xz;
    float s = 1e9;
    bool inside = false;
    vec2 a = poly[0];
    float fa = feather[0];
    for (int i = 0; i < POINTS; i++) {
      if (i >= count) break;
      int j = i + 1 < count ? i + 1 : 0;
      vec2 b = poly[j];
      float f = feather[i];
      vec2 e = b - a, w = q - a;
      float t = clamp(dot(w, e) / dot(e, e), 0.0, 1.0);
      s = min(s, length(w - e * t) / max(f, 1e-3));
      if ((a.y > q.y) != (b.y > q.y) && q.x < a.x + (q.y - a.y) / (b.y - a.y) * e.x) inside = !inside;
      a = b;
    }
    float m = peak * smoothstep(-${FEATHER_HALF.toFixed(4)}, ${FEATHER_HALF.toFixed(4)}, inside ? s : -s);
    gl_FragColor = vec4(colour.rgb, colour.a * m * fade);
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
  /** The material for a retail name on a shape (whose extent a round
   * backing needs; a mask backing finds its mask by the shape's part name),
   * or null for one the screen doesn't draw. */
  get(name: string, geo?: THREE.BufferGeometry, part?: string): THREE.ShaderMaterial | null;
  /** A picture for an icon (TitleIcon, SavedGameIcon), one material each. */
  icon(picture: THREE.Texture | null): THREE.ShaderMaterial & { picture(t: THREE.Texture | null): void };
  /** The press glow of the A or B pod (EggGlow), clear at rest. */
  glow(which: "A" | "B"): THREE.ShaderMaterial;
  /** Light an A or B pod's glow, fading out over FLASH seconds. */
  flash(which: "A" | "B", seconds: number): void;
  /** Hold a pod's glow at HOVER while the pointer is on it (null for none). */
  hover(which: "A" | "B" | null): void;
  advance(seconds: number): void;
}

/** The materials, a mask backing finding its mask in `masks` by its part
 * (the Games screen's own unless given: the message overlay has its own).
 * `cull`: a falloff draws one side unless the retail table marks it
 * MATINFO_CULL_NONE (`twoSided`), as retail does (materials.cpp); without
 * it every falloff draws both sides, as the Games screen's do. */
export function createFilesMaterials(masks: Record<string, Mask> = MASKS, opts: { cull?: boolean } = {}): FilesMaterials {
  const made = new Map<string, THREE.ShaderMaterial | null>();
  const pulsing: THREE.ShaderMaterial[] = [];
  const clear = () => { const m = falloff(MATERIALS.eggGlow); m.uniforms.fade!.value = 0; return m; };
  const glows = { A: { m: clear(), at: -Infinity }, B: { m: clear(), at: -Infinity } };
  let hovered: "A" | "B" | null = null;
  const extentOf = (geo?: THREE.BufferGeometry) => {
    if (!geo || !geo.getAttribute("position") || geo.type === "CircleGeometry") return new THREE.Vector4(0, 0, 0, 0);
    if (!geo.boundingBox) geo.computeBoundingBox();
    const b = geo.boundingBox!;
    return new THREE.Vector4(b.min.x, b.min.z, b.max.x, b.max.z);
  };
  const make = (name: string, geo?: THREE.BufferGeometry, part?: string): THREE.ShaderMaterial | null => {
    const f = FALLOFFS[name];
    if (f) return falloff({ ...f, twoSided: opts.cull ? !!f.twoSided : true });
    const b = BACKINGS[name];
    if (b?.kind === "round") return shader(BACKING_FRAG, { colour: { value: v4(b.colour) }, extent: { value: extentOf(geo) }, mask: { value: new THREE.Vector2(b.factor, b.max) } });
    if (b?.kind === "mask") {
      const m = part ? masks[part] : undefined;
      if (!m) throw new Error(`no mask for ${name} on ${part ?? "a shape with no name"}`);
      const poly = Array.from({ length: MASK_POINTS }, (_, i) => new THREE.Vector2(...(m.polygon[i] ?? [0, 0])));
      const feather = Array.from({ length: MASK_POINTS }, (_, i) => m.feather[i] ?? 1);
      return shader(MASK_FRAG, { colour: { value: v4(b.colour) }, poly: { value: poly }, feather: { value: feather }, count: { value: m.polygon.length }, peak: { value: m.peak } });
    }
    switch (name) {
      case "Black80": return shader(SOLID_FRAG, { colour: { value: v4([0, 0, 0, 204]) } });
      // The CD player's time box and knob (materials_retail.inl:67, 59).
      case "Material #133": return shader(SOLID_FRAG, { colour: { value: v4([0, 0, 0, 192]) } });
      // The CD player's icons (materials_retail.inl:61), the type colour on a mesh.
      case "NavType": return shader(SOLID_FRAG, { colour: { value: v4([190, 250, 94, 178]) } });
      case "GameHilite33": return shader(SOLID_FRAG, { colour: { value: v4([221, 208, 120, 178]) } });
      // The pulse sets the front's alpha (64 to 192) each frame.
      case "EggGlowPulse": { const m = falloff({ side: [178, 208, 0, 0], front: [255, 255, 128, 192] }); pulsing.push(m); return m; }
      default: return null;
    }
  };
  return {
    get(name, geo, part) {
      // A backing's mask runs on its own shape: one material per shape.
      const key = BACKINGS[name] ? `${name}@${geo?.uuid ?? ""}` : name;
      if (!made.has(key)) made.set(key, make(name, geo, part));
      return made.get(key)!;
    },
    icon(picture) {
      const m = shader(ICON_FRAG, { map: { value: picture }, has: { value: picture ? 1 : 0 }, mask: { value: new THREE.Vector2(ICON_MASK.factor, ICON_MASK.max) } }) as THREE.ShaderMaterial & { picture(t: THREE.Texture | null): void };
      m.picture = (t) => { m.uniforms.map!.value = t; m.uniforms.has!.value = t ? 1 : 0; };
      return m;
    },
    glow: (which) => glows[which].m,
    flash(which, seconds) { glows[which].at = seconds; },
    hover(which) { hovered = which; },
    advance(seconds) {
      const level = pulse(seconds);
      for (const m of pulsing) (m.uniforms.front!.value as THREE.Vector4).w = (level * 128 + 64) / 255;
      for (const [k, g] of Object.entries(glows)) g.m.uniforms.fade!.value = Math.max(hovered === k ? HOVER : 0, 1 - (seconds - g.at) / FLASH);
    },
  };
}
