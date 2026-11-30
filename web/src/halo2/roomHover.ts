// What the room shows under the pointer: a soft green glow around the thing
// a click would answer, and a small label beside the pointer saying what the
// click will do. ./room.ts decides what is lit (./roomState.ts, `glowSet` and
// `tipFor`); this file draws it. See docs/apps/h2-web/web-room.md, "The pointer".

import * as THREE from "three";
import type { Tip } from "./roomState";

/** The glow's look. */
export const HOVER = {
  colour: "#7cff3a",
  /** How far the glow reaches from the thing's edge, as a share of the view's height. */
  reach: 0.017,
  /** Its brightness at the edge, and the faint wash over the thing itself. */
  rim: 0.5,
  wash: 0.012,
  /** The shimmer: how deep, and seconds for a band to cross. */
  shimmer: 0.24,
  shimmerTime: 3.6,
  /** Seconds to come up and to die away. */
  fade: [0.1, 0.28] as const,
} as const;

/** A mesh on this layer is drawn into the glow. */
export const GLOW_LAYER = 1;
/** The room's click targets (hit_<target>) live on this layer: the camera does not draw it, the pointer's ray reads it. */
export const HIT_LAYER = 2;

const VERT = /* glsl */ `varying vec2 vUv; void main() { vUv = uv; gl_Position = vec4(position.xy, 0.0, 1.0); }`;

const BLUR = /* glsl */ `
  uniform sampler2D from; uniform vec2 step; varying vec2 vUv;
  void main() {
    float sum = texture2D(from, vUv).r * 0.1964;
    sum += (texture2D(from, vUv + step).r + texture2D(from, vUv - step).r) * 0.1750;
    sum += (texture2D(from, vUv + step * 2.0).r + texture2D(from, vUv - step * 2.0).r) * 0.1210;
    sum += (texture2D(from, vUv + step * 3.0).r + texture2D(from, vUv - step * 3.0).r) * 0.0650;
    sum += (texture2D(from, vUv + step * 4.0).r + texture2D(from, vUv - step * 4.0).r) * 0.0272;
    sum += (texture2D(from, vUv + step * 5.0).r + texture2D(from, vUv - step * 5.0).r) * 0.0136;
    gl_FragColor = vec4(sum, sum, sum, 1.0);
  }`;

const LAY = /* glsl */ `
  uniform sampler2D shape; uniform sampler2D soft; uniform vec3 colour;
  uniform float level; uniform float time; uniform float rim; uniform float wash; uniform float shimmer; uniform float shimmerTime;
  varying vec2 vUv;
  void main() {
    float inside = texture2D(shape, vUv).r;
    float around = smoothstep(0.0, 0.5, texture2D(soft, vUv).r);
    float band = 1.0 - shimmer + shimmer * sin(6.2832 * (time / shimmerTime) - (vUv.x * 0.6 + vUv.y) * 13.0);
    float glow = (around * (1.0 - inside) * rim + inside * wash) * band * level;
    gl_FragColor = vec4(colour * glow, 1.0);
    #include <colorspace_fragment>
  }`;

export interface Glow {
  /** Draw the glow of every mesh on GLOW_LAYER over the frame just drawn. `level` is 0 to 1. */
  render(scene: THREE.Scene, camera: THREE.Camera, level: number, seconds: number): void;
  /** The drawing buffer's size, in pixels. */
  setSize(width: number, height: number): void;
  dispose(): void;
}

export function createGlow(renderer: THREE.WebGLRenderer): Glow {
  const target = (depth: boolean) => new THREE.WebGLRenderTarget(4, 4, { depthBuffer: depth, minFilter: THREE.LinearFilter, magFilter: THREE.LinearFilter });
  const shape = target(true), across = target(false), soft = target(false);
  const white = new THREE.MeshBasicMaterial({ color: 0xffffff, side: THREE.DoubleSide, toneMapped: false });
  const flat = { depthTest: false, depthWrite: false, toneMapped: false } as const;
  const blur = new THREE.ShaderMaterial({ uniforms: { from: { value: null as THREE.Texture | null }, step: { value: new THREE.Vector2() } }, vertexShader: VERT, fragmentShader: BLUR, ...flat });
  const lay = new THREE.ShaderMaterial({
    uniforms: {
      shape: { value: shape.texture }, soft: { value: soft.texture }, colour: { value: new THREE.Color(HOVER.colour) },
      level: { value: 0 }, time: { value: 0 }, rim: { value: HOVER.rim }, wash: { value: HOVER.wash }, shimmer: { value: HOVER.shimmer }, shimmerTime: { value: HOVER.shimmerTime },
    },
    vertexShader: VERT, fragmentShader: LAY, transparent: true, blending: THREE.AdditiveBlending, ...flat,
  });
  const quad = new THREE.Mesh(new THREE.PlaneGeometry(2, 2), blur);
  quad.frustumCulled = false;
  const stage = new THREE.Scene();
  stage.add(quad);
  const eye = new THREE.OrthographicCamera(-1, 1, 1, -1, 0, 1);
  let reach = 1;

  const pass = (material: THREE.ShaderMaterial, to: THREE.WebGLRenderTarget | null) => {
    quad.material = material;
    renderer.setRenderTarget(to);
    renderer.render(stage, eye);
  };

  return {
    render(scene, camera, level, seconds) {
      if (level < 0.004) return;
      const before = { layers: camera.layers.mask, background: scene.background, override: scene.overrideMaterial, target: renderer.getRenderTarget(), clear: renderer.autoClear };
      // The lit things alone, white on black.
      camera.layers.set(GLOW_LAYER);
      scene.background = null;
      scene.overrideMaterial = white;
      renderer.autoClear = true;
      renderer.setRenderTarget(shape);
      renderer.render(scene, camera);
      camera.layers.mask = before.layers;
      scene.background = before.background;
      scene.overrideMaterial = before.override;
      // Softened, across and then down.
      blur.uniforms.from!.value = shape.texture;
      blur.uniforms.step!.value.set(reach / across.width, 0);
      pass(blur, across);
      blur.uniforms.from!.value = across.texture;
      blur.uniforms.step!.value.set(0, reach / soft.height);
      pass(blur, soft);
      // Laid over the frame.
      lay.uniforms.level!.value = level;
      lay.uniforms.time!.value = seconds;
      renderer.autoClear = false;
      pass(lay, before.target);
      renderer.autoClear = before.clear;
    },
    setSize(width, height) {
      const w = Math.max(4, Math.round(width / 2)), h = Math.max(4, Math.round(height / 2));
      shape.setSize(w, h);
      across.setSize(Math.max(4, w >> 1), Math.max(4, h >> 1));
      soft.setSize(Math.max(4, w >> 1), Math.max(4, h >> 1));
      // Five taps each way cover the reach.
      reach = (HOVER.reach * (h >> 1)) / 5;
    },
    dispose() {
      for (const t of [shape, across, soft]) t.dispose();
      for (const m of [white, blur, lay]) m.dispose();
      quad.geometry.dispose();
    },
  };
}

export interface TipLabel {
  /** Show a label with its top left at a point of the window; null hides it. */
  show(tip: Tip | null, x?: number, y?: number): void;
  dispose(): void;
}

/** The label by the pointer: a round badge with the button's letter, then the words (styles.css, `.room-tip`). */
export function createTip(surface: HTMLElement): TipLabel {
  const el = document.createElement("div");
  el.className = "room-tip";
  el.setAttribute("aria-hidden", "true");
  const badge = el.appendChild(document.createElement("i"));
  const words = el.appendChild(document.createElement("span"));
  surface.append(el);
  let shown = "";
  return {
    show(tip, x = 0, y = 0) {
      if (!tip) { el.classList.remove("on"); return; }
      const key = `${tip.badge} ${tip.text} ${tip.off ? 1 : 0}`;
      if (key !== shown) { shown = key; badge.textContent = tip.badge; words.textContent = tip.text; el.classList.toggle("off", !!tip.off); }
      // Keep it inside the window: flip to the pointer's other side at the right and bottom edges.
      const w = el.offsetWidth, h = el.offsetHeight;
      const left = x + w > window.innerWidth - 8 ? Math.max(8, x - w - 28) : x;
      const top = y + h > window.innerHeight - 8 ? Math.max(8, y - h - 36) : y;
      el.style.transform = `translate(${Math.round(left)}px, ${Math.round(top)}px)`;
      el.classList.add("on");
    },
    dispose() { el.remove(); },
  };
}
