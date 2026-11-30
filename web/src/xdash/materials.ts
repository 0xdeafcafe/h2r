// The main menu's materials by their retail names (docs/live/web/xdash.md,
// "Materials"): the colours and formulas are the retail table's, as Theseus
// documents them (THIRD_PARTIES.md); the shaders are this project's.

import * as THREE from "three";
import { ballMaterial } from "./ball";
import { type Falloff, MATERIALS, falloff } from "./falloff";
import { hiliteTexture } from "./hiliteTextures";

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

// GameHilite (materials.cpp:742-761): the bar's texture modulated, its
// RGB drawn as is on the mesh's own UVs, alpha the pulse (level 1 gives 1,
// level 0 gives 0.75). Which bar it is comes from the texture
// (hiliteTextures.ts): GameHilite_01 for the selected bar, outline for the
// List's others. Back faces are culled, as CAppearance::Render sets
// (CULLMODE CCW, theseus/ShapeRender.md): drawn, the bar's back and inner
// walls lay a flat band of the texture's end column over the far end.
const HILITE_FRAG = /* glsl */ `
  uniform float level;
  uniform float fade;
  uniform sampler2D map;
  varying vec2 vUv;
  void main() {
    gl_FragColor = vec4(texture2D(map, vUv).rgb, (level * 0.25 + 0.75) * fade);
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

/** The pulse every GameHilite shares, so all of them pulse in step. */
const HILITE_LEVEL: THREE.IUniform<number> = { value: 1 };

/** Set the shared GameHilite pulse from the clock (seconds). */
export const pulseHilites = (seconds: number) => { HILITE_LEVEL.value = pulse(seconds); };

/** A GameHilite drawing `texture` on the mesh's UVs. */
export function gameHilite(texture: "GameHilite_01" | "outline" = "GameHilite_01"): THREE.ShaderMaterial {
  return plain(HILITE_FRAG, { level: HILITE_LEVEL, map: { value: hiliteTexture(texture) } }, THREE.FrontSide);
}

/** An MK_MODULATE material drawing `map`'s RGB on the mesh's UVs at the
 * shared pulse's alpha, as GameHilite does (materials.cpp:742-761): Live
 * Today's bars, chrome, footer and header band. */
export function modulate(map: THREE.Texture): THREE.ShaderMaterial {
  return plain(HILITE_FRAG, { level: HILITE_LEVEL, map: { value: map } }, THREE.DoubleSide);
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
      case "GameHilite": return gameHilite();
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
      pulseHilites(seconds);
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
