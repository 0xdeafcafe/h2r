// The sun's shadow map in two parts: the level's casters, drawn when
// something about them changes (the level, the sun, the height cut, the
// opening sweep), and the casters that move (players, vehicles, objects,
// projectiles), drawn on top of a copy of the first every frame. three.js
// has one map per light and clears it before drawing, so this does the
// light's pass in two steps: the static depth is kept in a target of its own
// and copied back with a depth blit, and the renderer's clear of the map is
// skipped for the moving casters. The map ends up what one pass over everything would give.
//
// The static casters are on layer `STATIC_LAYER` as well as the default one
// (so the camera and the raycasters see them as before): the static pass
// draws that layer, the per-frame pass the rest by switching their
// `castShadow` off for its length.

import * as THREE from "three";

export const STATIC_LAYER = 1;

export class StaticShadow {
  private depth: THREE.WebGLRenderTarget | null = null;
  private casters: THREE.Mesh[] = [];
  private key = "";
  private readonly gl: WebGL2RenderingContext;
  /** Frames drawn the cached way and static passes made (for the perf harness). */
  stats = { cached: 0, statics: 0 };

  constructor(private renderer: THREE.WebGLRenderer, private sun: THREE.DirectionalLight, private scene: THREE.Scene, private camera: THREE.Camera) {
    this.gl = renderer.getContext() as WebGL2RenderingContext;
  }

  /** The level's casters (from a new level, or none). */
  setCasters(meshes: readonly THREE.Mesh[]) {
    this.casters = [...meshes];
    for (const m of this.casters) m.layers.enable(STATIC_LAYER);
    this.key = "";
  }

  /** The static part must be drawn again. */
  invalidate() { this.key = ""; }

  private fbo(target: THREE.WebGLRenderTarget): WebGLFramebuffer | null {
    return (this.renderer.properties.get(target) as { __webglFramebuffer?: WebGLFramebuffer }).__webglFramebuffer ?? null;
  }

  private hidden: THREE.Mesh[] = [];
  private clear: THREE.WebGLRenderer["clear"] | null = null;

  /** Call before the frame is drawn. `key` names the state of the static
   *  casters: a change redraws them. The renderer then makes the moving
   *  casters' pass itself, as part of drawing the frame, over the copy of the
   *  static depth (its clipping state, which the shadow materials need, is
   *  not reachable from here). `end` undoes what this set up. */
  begin(key: string) {
    const sm = this.renderer.shadowMap, shadow = this.sun.shadow;
    const map = shadow.map as THREE.WebGLRenderTarget | null;
    const lone = (shadow as unknown as { getViewportCount?: () => number }).getViewportCount?.() ?? 1;
    if (!sm.enabled || !this.sun.castShadow || !this.casters.length || lone !== 1 || !map?.depthTexture || !this.fbo(map)) { sm.autoUpdate = true; return; }
    sm.autoUpdate = false;
    if (!this.depth || this.depth.width !== map.width || this.depth.height !== map.height) {
      this.depth?.depthTexture?.dispose();
      this.depth?.dispose();
      const d = new THREE.DepthTexture(map.width, map.height, map.depthTexture.type);
      d.format = map.depthTexture.format;
      this.depth = new THREE.WebGLRenderTarget(map.width, map.height, { depthTexture: d });
      // Make the framebuffer exist.
      const was = this.renderer.getRenderTarget();
      this.renderer.setRenderTarget(this.depth);
      this.renderer.setRenderTarget(was);
      this.key = "";
    }
    if (key !== this.key) {
      this.key = key;
      this.stats.statics++;
      // A frame that draws nothing but the static casters' shadows: the camera sees no layer.
      this.dummy ??= new THREE.WebGLRenderTarget(1, 1);
      const was = this.renderer.getRenderTarget(), mask = this.camera.layers.mask;
      shadow.camera.layers.set(STATIC_LAYER);
      this.camera.layers.mask = 0;
      sm.needsUpdate = true;
      const info = this.renderer.info.autoReset;
      this.renderer.info.autoReset = false;
      this.renderer.setRenderTarget(this.dummy);
      this.renderer.render(this.scene, this.camera);
      this.renderer.setRenderTarget(was);
      this.renderer.info.autoReset = info;
      this.camera.layers.mask = mask;
      shadow.camera.layers.set(0);
      this.blit(map, this.depth);
    } else {
      this.blit(this.depth, map);
    }
    // The renderer's pass, over the copy: the moving casters only, no clear of the map.
    for (const m of this.casters) if (m.castShadow) { m.castShadow = false; this.hidden.push(m); }
    const clear = this.clear = this.renderer.clear;
    const renderer = this.renderer;
    renderer.clear = (...a: Parameters<THREE.WebGLRenderer["clear"]>) => { if (renderer.getRenderTarget() !== map) clear.apply(renderer, a); };
    sm.needsUpdate = true;
    this.stats.cached++;
  }

  end() {
    if (this.clear) { this.renderer.clear = this.clear; this.clear = null; }
    for (const m of this.hidden) m.castShadow = true;
    this.hidden.length = 0;
  }

  private dummy: THREE.WebGLRenderTarget | null = null;

  /** Copies one target's depth into the other's. */
  private blit(from: THREE.WebGLRenderTarget, to: THREE.WebGLRenderTarget) {
    const gl = this.gl, was = this.renderer.getRenderTarget();
    const a = this.fbo(from), b = this.fbo(to);
    // The renderer's own binding cache stays right: bind `to` through it, then read from the other.
    this.renderer.setRenderTarget(to);
    gl.bindFramebuffer(gl.READ_FRAMEBUFFER, a);
    gl.blitFramebuffer(0, 0, from.width, from.height, 0, 0, to.width, to.height, gl.DEPTH_BUFFER_BIT, gl.NEAREST);
    gl.bindFramebuffer(gl.READ_FRAMEBUFFER, b);
    this.renderer.setRenderTarget(was);
  }

  dispose() {
    this.depth?.depthTexture?.dispose();
    this.depth?.dispose();
    this.depth = null;
    this.dummy?.dispose();
    this.dummy = null;
  }
}
