// The main menu's materials by their retail names (docs/live/web/xdash.md,
// "Materials"): the colours and formulas are the retail table's, as Theseus
// documents them (THIRD_PARTIES.md); the shaders are this project's.

import * as THREE from "three";
import { ballMaterial } from "./ball";
import { type Falloff, MATERIALS, falloff } from "./falloff";

/** The pulse two materials share: 1 at the start of each two second cycle,
 * 0 halfway: 1 - |sin(t * PI / 2)|. */
export const pulse = (seconds: number) => 1 - Math.abs(Math.sin(seconds * 0.5 * Math.PI));

const FALLOFFS: Record<string, Falloff> = {
  "FlatSrfc/PodParts": MATERIALS.podParts,
  // The orb's harness sphere (Main_memory_pod03): PodParts at about half the
  // side alpha, which matches the retail capture's fainter rim.
  PodHarness: { ...MATERIALS.podParts, side: [191, 255, 107, 26] },
  MenuCell: MATERIALS.menuCell,
  "CellEgg/Parts": MATERIALS.egg,
  Tubes: MATERIALS.tubes,
  FlatSurfaces: MATERIALS.flat,
  FlatSurfaces2sided: { ...MATERIALS.flat, twoSided: true },
  // The pulse sets the front's alpha (64 to 192) each frame.
  EggGlowPulse: { side: [178, 208, 0, 0], front: [255, 255, 128, 192] },
};

// A black disc fading from opaque at its middle to clear at its rim: the
// round mask (1 - d) on the disc's own UVs.
const BACKING_FRAG = /* glsl */ `
  uniform vec4 colour;
  uniform float fade;
  varying vec2 vUv;
  void main() {
    float mask = clamp(1.0 - length(vUv * 2.0 - 1.0), 0.0, 1.0);
    gl_FragColor = vec4(colour.rgb, colour.a * mask * fade);
  }
`;

// The selected bar: a yellow green, darker across its middle, lighter at its
// top and bottom edges and at its ends; drawn as is, its alpha pulsing
// between 0.75 and 1. Painted across the bar's own extent (x, z).
const hiliteFrag = (plane: "xz" | "xy") => /* glsl */ `
  uniform float level;
  uniform float fade;
  uniform vec4 extent;
  varying vec3 vLocal;
  void main() {
    vec2 uv = (vLocal.${plane} - extent.xy) / (extent.zw - extent.xy);
    float across = abs(uv.y * 2.0 - 1.0);
    vec3 c = mix(vec3(95.0, 114.0, 0.0), vec3(158.0, 185.0, 0.0), smoothstep(0.3, 1.0, across));
    float end = max(smoothstep(0.985, 1.0, uv.x), 1.0 - smoothstep(0.0, 0.015, uv.x));
    c = mix(c, vec3(176.0, 206.0, 0.0), end);
    gl_FragColor = vec4(c / 255.0, (level * 0.25 + 0.75) * fade);
  }
`;
const LOCAL_VERT = /* glsl */ `
  varying vec3 vLocal;
  varying vec2 vUv;
  void main() {
    vLocal = position;
    vUv = uv;
    gl_Position = projectionMatrix * modelViewMatrix * vec4(position, 1.0);
  }
`;

export const plain = (frag: string, uniforms: Record<string, THREE.IUniform>, side: THREE.Side = THREE.DoubleSide) =>
  new THREE.ShaderMaterial({ uniforms: { fade: { value: 1 }, ...uniforms }, vertexShader: LOCAL_VERT, fragmentShader: frag, transparent: true, depthWrite: false, side });

/** GameHilite on a bar whose own extent (x0, y0, x1, y1) lies in `plane`
 * (the main menu's bars lie in x and z, the kit's in x and y); `set` takes
 * the pulse. */
export function gameHilite(extent: THREE.Vector4, plane: "xz" | "xy"): { material: THREE.ShaderMaterial; set: (level: number) => void } {
  const m = plain(hiliteFrag(plane), { level: { value: 1 }, extent: { value: extent } });
  return { material: m, set: (level) => { m.uniforms.level!.value = level; } };
}

export interface Materials {
  /** The material for a retail name, or null for one the menu doesn't draw at rest. */
  get(name: string): THREE.Material | null;
  /** Run the pulses and the flash to the clock (seconds). */
  advance(seconds: number): void;
  /** Light EggGlow, which then fades out over FLASH seconds (the A press). */
  flash(seconds: number): void;
  /** Hold EggGlow at HOVER while the pointer is on the pod. */
  hover(on: boolean): void;
  /** A game's picture in the orb's glass, fading in from the clock (seconds); null fades it out. */
  orbArt(picture: THREE.Texture | null, seconds: number): void;
}

/** How long EggGlow takes to fade out after a press (seconds). */
export const FLASH = 1.25;

/** EggGlow's strength while the pointer is on its pod: this project's own
 * (the retail has no pointer), set by eye. */
export const HOVER = 0.45;

export function createMaterials(): Materials {
  const made = new Map<string, THREE.Material | null>();
  const pulsing: { m: THREE.ShaderMaterial; set: (level: number) => void }[] = [];
  let glow: THREE.ShaderMaterial | null = null;
  let ball: THREE.ShaderMaterial | null = null;
  let art: { picture: THREE.Texture | null; to: number; at: number } = { picture: null, to: 0, at: 0 };
  let flashed = -Infinity;
  let hovered = false;
  const make = (name: string): THREE.Material | null => {
    const f = FALLOFFS[name];
    if (f) {
      const m = falloff(f);
      if (name === "EggGlowPulse") pulsing.push({ m, set: (level) => { (m.uniforms.front!.value as THREE.Vector4).w = (level * 128 + 64) / 255; } });
      return m;
    }
    switch (name) {
      case "MainMenuOrb": return (ball = ballMaterial());
      case "TextBacking": return plain(BACKING_FRAG, { colour: { value: new THREE.Vector4(0, 0, 0, 1) } });
      case "GameHilite": {
        const { material: m, set } = gameHilite(new THREE.Vector4(-44.6, -8.88, 3.03, -2.79), "xz");
        pulsing.push({ m, set });
        return m;
      }
      // Clear at rest; lit by a press, then fading out (flash).
      case "EggGlow": {
        const m = falloff(MATERIALS.eggGlow);
        m.uniforms.fade!.value = 0;
        glow = m;
        return m;
      }
      // The rest are only on parts the retail menu hides.
      default: return null;
    }
  };
  return {
    get(name) {
      if (!made.has(name)) made.set(name, make(name));
      return made.get(name)!;
    },
    advance(seconds) {
      const level = pulse(seconds);
      for (const p of pulsing) p.set(level);
      if (glow) glow.uniforms.fade!.value = Math.max(hovered ? HOVER : 0, 1 - (seconds - flashed) / FLASH);
      if (ball) {
        // The picture fades into the glass over half a second.
        const step = art.at ? Math.min(1, (seconds - art.at) / 0.5) : 1;
        const u = ball.uniforms;
        u.art!.value = art.picture ? (art.to ? step : 1 - step) : 0;
        if (art.picture) {
          u.picture!.value = art.picture;
          const img = art.picture.image as { width?: number; height?: number } | undefined;
          u.shape!.value = img?.width && img.height ? img.width / img.height : 1;
        }
      }
    },
    orbArt(picture, seconds) {
      if (picture) art = { picture, to: 1, at: seconds };
      else if (art.picture) art = { ...art, to: 0, at: seconds };
    },
    flash(seconds) { flashed = seconds; },
    hover(on) { hovered = on; },
  };
}
