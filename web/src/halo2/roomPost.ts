// Depth of field for the Xbox room (the high tier, ./roomState.ts): the
// scene goes to a half-float target with its depth, and a pass at half the
// picture's size gathers a disc of samples around each pixel, as wide as
// that pixel is out of focus. A sample only counts where its own blur
// reaches the pixel, so a sharp console does not smear over the soft wall
// behind it. A last pass at full size keeps the sharp scene where no blur
// reaches, takes the gather where it does, tone maps and lays film grain
// over the result. See docs/apps/h2-web/web-room.md,
// "Depth of field".

import * as THREE from "three";
import { fitTarget } from "./fitTarget";

export const LENS = {
  /** Blur per unit of |1/focus - 1/distance|, as a fraction of the picture's height. */
  aperture: 0.045,
  /** The widest blur, as a fraction of the picture's height. */
  widest: 0.018,
  /** Film grain, as a share of the display's range; it is strongest in the mid tones. */
  grain: 0.035,
} as const;

/** The blur's gather, at half the picture's size: each pixel's out-of-focus
 * colour, and in alpha how far blur reaches it (its own, or a blurred
 * neighbour's spreading over it). Linear light, into a half-float target. */
const GATHER = /* glsl */ `
  #include <packing>
  uniform sampler2D colour; uniform sampler2D depth;
  uniform vec2 texel; uniform float near; uniform float far; uniform float focus; uniform float aperture; uniform float widest; uniform float height;
  varying vec2 vUv;

  /** A pixel's blur in pixels of the full picture, and its distance. */
  vec2 blurAt(vec2 uv) {
    float z = -perspectiveDepthToViewZ(texture2D(depth, uv).x, near, far);
    return vec2(min(abs(1.0 / focus - 1.0 / z) * aperture, widest) * height, z);
  }

  void main() {
    vec2 mine = blurAt(vUv);
    vec3 sum = texture2D(colour, vUv).rgb;
    float count = 1.0;
    float most = widest * height;
    float spread = smoothstep(0.5, 1.5, mine.x);
    // A golden-angle spiral of about fifty samples out to the widest blur,
    // turned by a different amount at each pixel so its pattern reads as grain.
    float grow = most * most / 100.0;
    float radius = sqrt(grow);
    float turn = fract(sin(dot(gl_FragCoord.xy, vec2(12.9898, 78.233))) * 43758.5453) * 6.2831853;
    for (int i = 0; i < 64 && radius < most; i++) {
      vec2 at = vUv + vec2(cos(turn), sin(turn)) * texel * radius;
      vec2 theirs = blurAt(at);
      // Something behind this pixel spreads over it no further than this pixel's own blur.
      if (theirs.y > mine.y) theirs.x = min(theirs.x, mine.x * 2.0);
      float reach = smoothstep(radius - 0.5, radius + 0.5, theirs.x);
      sum += mix(sum / count, texture2D(colour, at).rgb, reach);
      count += 1.0;
      spread = max(spread, reach * smoothstep(0.5, 1.5, theirs.x));
      radius += grow / radius;
      turn += 2.39996323;
    }
    gl_FragColor = vec4(sum / count, spread);
  }`;

/** The picture at full size: the sharp scene where nothing is blurred, the
 * gather where something is, then tone mapping and film grain. */
const COMPOSE = /* glsl */ `
  uniform sampler2D colour; uniform sampler2D blurred; uniform float grain; uniform float time;
  varying vec2 vUv;
  void main() {
    vec4 soft = texture2D(blurred, vUv);
    gl_FragColor = vec4(mix(texture2D(colour, vUv).rgb, soft.rgb, soft.a), 1.0);
    #include <tonemapping_fragment>
    #include <colorspace_fragment>
    // Grain, new every frame, fading out toward black and white.
    vec2 cell = gl_FragCoord.xy + fract(time * vec2(7.13, 3.71)) * 512.0;
    float speck = fract(sin(dot(cell, vec2(127.1, 311.7))) * 43758.5453) - 0.5;
    float luma = dot(gl_FragColor.rgb, vec3(0.3, 0.6, 0.1));
    gl_FragColor.rgb += speck * grain * (0.35 + 2.6 * luma * (1.0 - luma));
  }`;

const VERT = /* glsl */ `varying vec2 vUv; void main() { vUv = uv; gl_Position = vec4(position.xy, 0.0, 1.0); }`;

export interface Post {
  /** Draw the scene with the lens focused `focus` metres away; `seconds` moves the grain. */
  render(scene: THREE.Scene, camera: THREE.PerspectiveCamera, focus: number, seconds: number): void;
  setSize(width: number, height: number): void;
  dispose(): void;
}

export function createPost(renderer: THREE.WebGLRenderer): Post {
  const target = new THREE.WebGLRenderTarget(1, 1, { type: THREE.HalfFloatType, samples: 4, depthTexture: new THREE.DepthTexture(1, 1) });
  const half = new THREE.WebGLRenderTarget(1, 1, { type: THREE.HalfFloatType, depthBuffer: false });
  const gather = new THREE.ShaderMaterial({
    uniforms: {
      colour: { value: target.texture }, depth: { value: target.depthTexture }, texel: { value: new THREE.Vector2() },
      near: { value: 0.1 }, far: { value: 30 }, focus: { value: 2 }, aperture: { value: LENS.aperture }, widest: { value: LENS.widest }, height: { value: 1 },
    },
    vertexShader: VERT,
    fragmentShader: GATHER,
    depthTest: false,
    depthWrite: false,
    // The gather's own alpha is its reach; it is not blended.
    blending: THREE.NoBlending,
    // Linear light out; the compose pass tone maps.
    toneMapped: false,
  });
  const compose = new THREE.ShaderMaterial({
    uniforms: { colour: { value: target.texture }, blurred: { value: half.texture }, grain: { value: LENS.grain }, time: { value: 0 } },
    vertexShader: VERT,
    fragmentShader: COMPOSE,
    depthTest: false,
    depthWrite: false,
  });
  // One triangle that covers the view.
  const triangle = new THREE.BufferGeometry();
  triangle.setAttribute("position", new THREE.Float32BufferAttribute([-1, -1, 0, 3, -1, 0, -1, 3, 0], 3));
  triangle.setAttribute("uv", new THREE.Float32BufferAttribute([0, 0, 2, 0, 0, 2], 2));
  const quad = new THREE.Mesh(triangle, gather);
  quad.frustumCulled = false;
  const flat = new THREE.Scene();
  flat.add(quad);
  const still = new THREE.Camera();

  return {
    render(scene, camera, focus, seconds) {
      compose.uniforms.time!.value = seconds;
      gather.uniforms.near!.value = camera.near;
      gather.uniforms.far!.value = camera.far;
      gather.uniforms.focus!.value = focus;
      renderer.setRenderTarget(target);
      renderer.render(scene, camera);
      quad.material = gather;
      renderer.setRenderTarget(half);
      renderer.render(flat, still);
      quad.material = compose;
      renderer.setRenderTarget(null);
      renderer.render(flat, still);
    },
    setSize(width, height) {
      // What the browser will hold (fitTarget): a big window may lose the
      // multisampling, or size; the half-size blur follows what it got.
      const [w, h] = fitTarget(renderer, target, width, height);
      fitTarget(renderer, half, w / 2, h / 2);
      (gather.uniforms.texel!.value as THREE.Vector2).set(1 / w, 1 / h);
      gather.uniforms.height!.value = h;
    },
    dispose() {
      target.dispose();
      half.dispose();
      gather.dispose();
      compose.dispose();
      triangle.dispose();
    },
  };
}
