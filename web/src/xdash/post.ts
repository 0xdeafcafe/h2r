// The frame's last pass (docs/live/web/xdash.md, "The frame"): the scene
// is drawn into a target, then onto the canvas through the display's
// response. Measured against the reference captures the falloff colours
// land as they are (gamma 1): the pass is here for the frame's fade.

import * as THREE from "three";

export const DISPLAY = {
  /** out = in ^ (1 / gamma). */
  gamma: 1,
};

export interface Post {
  readonly target: THREE.WebGLRenderTarget;
  resize(width: number, height: number): void;
  present(renderer: THREE.WebGLRenderer): void;
  dispose(): void;
}

export function createPost(): Post {
  const target = new THREE.WebGLRenderTarget(1, 1, { samples: 4, type: THREE.HalfFloatType });
  const material = new THREE.ShaderMaterial({
    uniforms: { frame: { value: target.texture }, gamma: { value: DISPLAY.gamma } },
    vertexShader: /* glsl */ `
      varying vec2 vUv;
      void main() { vUv = uv; gl_Position = vec4(position.xy, 0.0, 1.0); }
    `,
    fragmentShader: /* glsl */ `
      uniform sampler2D frame;
      uniform float gamma;
      varying vec2 vUv;
      void main() {
        vec3 c = max(texture2D(frame, vUv).rgb, 0.0);
        gl_FragColor = vec4(pow(c, vec3(1.0 / gamma)), 1.0);
      }
    `,
    depthTest: false,
    depthWrite: false,
  });
  const quad = new THREE.Mesh(new THREE.PlaneGeometry(2, 2), material);
  const scene = new THREE.Scene();
  scene.add(quad);
  const camera = new THREE.OrthographicCamera(-1, 1, 1, -1, 0, 1);
  return {
    target,
    resize(w, h) { target.setSize(w, h); },
    present(renderer) {
      renderer.setRenderTarget(null);
      renderer.render(scene, camera);
    },
    dispose() { target.dispose(); material.dispose(); quad.geometry.dispose(); },
  };
}
