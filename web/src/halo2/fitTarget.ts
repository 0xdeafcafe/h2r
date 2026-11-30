// A render target the browser can hold. A big window at a high pixel ratio
// can ask for more than the browser allows (Arc on the owner's Mac:
// "Texture total allocation size is too large"), and then every draw into
// it goes nowhere. So a target is
// allocated as soon as it is sized and the browser asked whether it took it;
// if not, it gives up its multisampling and, failing that, halves its size,
// until one fits. See docs/apps/h2-web/web-room.md, "Depth of field".

import type * as THREE from "three";

interface TargetGl { __webglFramebuffer?: WebGLFramebuffer; __webglMultisampledFramebuffer?: WebGLFramebuffer }

/** Whether the browser took `target`'s framebuffers (it must be allocated). */
function complete(renderer: THREE.WebGLRenderer, target: THREE.WebGLRenderTarget): boolean {
  const gl = renderer.getContext();
  const p = renderer.properties.get(target) as TargetGl;
  const was = gl.getParameter(gl.FRAMEBUFFER_BINDING) as WebGLFramebuffer | null;
  let ok = true;
  for (const fb of [p.__webglMultisampledFramebuffer, p.__webglFramebuffer]) {
    if (!fb) continue;
    gl.bindFramebuffer(gl.FRAMEBUFFER, fb);
    if (gl.checkFramebufferStatus(gl.FRAMEBUFFER) !== gl.FRAMEBUFFER_COMPLETE) ok = false;
  }
  gl.bindFramebuffer(gl.FRAMEBUFFER, was);
  return ok;
}

/** The size and samples a target will take, from what is wanted and what the browser refused. */
export function fallback(width: number, height: number, samples: number): [number, number, number] | null {
  if (samples > 0) return [width, height, 0];
  if (width <= 1 && height <= 1) return null;
  return [Math.max(1, Math.floor(width / 2)), Math.max(1, Math.floor(height / 2)), 0];
}

/** Size `target` to `width` x `height` and allocate it, stepping down
 * (`fallback`) until the browser takes it. A step down sticks: the target
 * keeps its samples off for later sizes. Returns the size it got. */
export function fitTarget(renderer: THREE.WebGLRenderer, target: THREE.WebGLRenderTarget, width: number, height: number): [number, number] {
  let w = Math.max(1, Math.round(width)), h = Math.max(1, Math.round(height));
  target.setSize(w, h);
  for (;;) {
    renderer.initRenderTarget(target);
    if (complete(renderer, target)) return [w, h];
    const next = fallback(w, h, target.samples);
    if (!next) return [w, h];
    [w, h] = next;
    target.samples = next[2];
    target.dispose(); // allocated again, with the new samples, on the next init
    target.setSize(w, h);
  }
}
