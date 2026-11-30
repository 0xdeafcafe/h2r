// The light the TV's picture throws on the room: the mean colour of what the
// tube shows (the boot animation, the dashboard, the game; a film keeps its
// own mean, room.ts `filmGlow`), read off
// the GPU a few times a second and eased, so the room takes the picture's
// colour and brightness. See docs/apps/h2-web/web-room-tv.md, "The TV's light".
import * as THREE from "three";
import { approach } from "./roomState";

/** The reader's grid (texels read back), its taps per texel a side, the
 * seconds between reads, the seconds the light takes to follow a read, and
 * the light per unit of the picture's mean (set by measurement so the main
 * menu and the no-disc screen light the room as their hand-set colours did:
 * docs/apps/h2-web/web-room-tv.md, "The TV's light"). */
export const TUBE_LIGHT = { grid: [16, 12] as const, taps: 4, every: 0.1, ease: 0.25, gain: 2.5 } as const;

/** The light's encoding in the read-back bytes: a power curve, so the dark
 * pictures (most of them) keep their steps in 8 bits. */
const CURVE = 2.2;

/** The mean of the read-back texels, linear RGB, into `out`. */
export function meanLight(bytes: Uint8Array, out: { r: number; g: number; b: number }) {
  const texels = bytes.length >> 2;
  let r = 0, g = 0, b = 0;
  for (let i = 0; i < texels; i++) {
    r += (bytes[i * 4]! / 255) ** CURVE;
    g += (bytes[i * 4 + 1]! / 255) ** CURVE;
    b += (bytes[i * 4 + 2]! / 255) ** CURVE;
  }
  const n = Math.max(1, texels);
  out.r = r / n; out.g = g / n; out.b = b / n;
}

export interface TubeLight {
  /** The picture's light on the room now, eased: linear RGB, its mean times
   * `TUBE_LIGHT.gain`, per unit of the tube's gain. */
  readonly glow: THREE.Color;
  /** Read `picture` when a read is due (none still pending), and ease the
   * light toward the last read by `dt` seconds; `snap` jumps to it (reduced
   * motion, or the tube just switched on). */
  step(picture: THREE.Texture | null, seconds: number, dt: number, snap: boolean): void;
  dispose(): void;
}

/** `changed` runs when a read moves the light, for a room that rests between frames (reduced motion). */
export function createTubeLight(renderer: THREE.WebGLRenderer, changed: () => void = () => {}): TubeLight {
  const [w, h] = TUBE_LIGHT.grid, n = TUBE_LIGHT.taps;
  const target = new THREE.WebGLRenderTarget(w, h, { depthBuffer: false, generateMipmaps: false, minFilter: THREE.NearestFilter, magFilter: THREE.NearestFilter });
  // Each texel the mean of n x n taps across its cell of the picture, as the
  // tube samples it (linear light), curved for the bytes.
  const material = new THREE.ShaderMaterial({
    uniforms: { picture: { value: null as THREE.Texture | null }, cell: { value: new THREE.Vector2(1 / w, 1 / h) } },
    vertexShader: /* glsl */ `
      varying vec2 vUv;
      void main() { vUv = uv; gl_Position = vec4(position.xy, 0.0, 1.0); }`,
    fragmentShader: /* glsl */ `
      uniform sampler2D picture; uniform vec2 cell; varying vec2 vUv;
      void main() {
        vec2 corner = vUv - 0.5 * cell;
        vec3 sum = vec3(0.0);
        for (int i = 0; i < ${n}; i++) for (int j = 0; j < ${n}; j++)
          sum += texture2D(picture, corner + (vec2(float(i), float(j)) + 0.5) / ${n}.0 * cell).rgb;
        gl_FragColor = vec4(pow(clamp(sum / ${n * n}.0, 0.0, 1.0), vec3(1.0 / ${CURVE.toFixed(1)})), 1.0);
      }`,
    depthTest: false,
    depthWrite: false,
    toneMapped: false,
  });
  const quad = new THREE.Mesh(new THREE.PlaneGeometry(2, 2), material);
  quad.frustumCulled = false;
  const scene = new THREE.Scene();
  scene.add(quad);
  const camera = new THREE.OrthographicCamera(-1, 1, 1, -1, 0, 1);
  const bytes = new Uint8Array(w * h * 4);
  const read = { r: 0, g: 0, b: 0 };
  const glow = new THREE.Color(0, 0, 0);
  let pending = false, last = -Infinity, gone = false, have = false;

  return {
    glow,
    step(picture, seconds, dt, snap) {
      if (picture && !pending && seconds - last >= TUBE_LIGHT.every) {
        last = seconds;
        material.uniforms.picture!.value = picture;
        const before = renderer.getRenderTarget(), auto = renderer.autoClear;
        renderer.autoClear = true;
        renderer.setRenderTarget(target);
        renderer.render(scene, camera);
        renderer.setRenderTarget(before);
        renderer.autoClear = auto;
        pending = true;
        renderer.readRenderTargetPixelsAsync(target, 0, 0, w, h, bytes).then(() => {
          pending = false;
          if (gone) return;
          const was = [read.r, read.g, read.b];
          meanLight(bytes, read);
          read.r *= TUBE_LIGHT.gain; read.g *= TUBE_LIGHT.gain; read.b *= TUBE_LIGHT.gain;
          // The first read is the light at once: there is nothing to ease from.
          if (!have) glow.setRGB(read.r, read.g, read.b);
          have = true;
          if (Math.abs(was[0]! - read.r) + Math.abs(was[1]! - read.g) + Math.abs(was[2]! - read.b) > 1e-3) changed();
        }, () => { pending = false; });
      }
      const k = snap ? 0 : TUBE_LIGHT.ease;
      if (have) glow.setRGB(approach(glow.r, read.r, dt, k), approach(glow.g, read.g, dt, k), approach(glow.b, read.b, dt, k));
    },
    dispose() {
      gone = true;
      target.dispose();
      material.dispose();
      quad.geometry.dispose();
    },
  };
}
