// Overlay layers (docs/live/web/xdash/overlays.md, "Overlays"): the retail engine's
// CLayer, as Theseus documents it (SceneGroups.md, "CLayer"). A layer draws
// over whatever level is current, from a fixed viewpoint of its own, and the
// level's camera does not move. It first lays a full-screen black quad at
// alpha `1 - transparency` over the level, then its children at full
// strength. The script shows a layer by writing transparency 0.25 and hides
// it with 1; the write starts a lerp of the alpha from where it is to
// `1 - transparency` over the layer's `fade`. While a layer is shown it takes
// the input (its Joystick is bound), and the level behind gets none.

import * as THREE from "three";
import { pose, type Viewpoint } from "./scene";

/** The retail numbers of a layer. */
export const LAYER = {
  /** ShowKeyboard, AskQuestion, ShowWaitCursor write transparency 0.25
   * [data] (D.xap:2794, 3012, 2878): black at 0.75 over the level. */
  shown: 0.25,
  /** The hide writes 1 [data] (D.xap:2718, 2883, 3161): no wash. */
  hidden: 1,
  /** The keyboard's and the message's fade [data] (D.xap:2637, 2806). */
  fade: 0.25,
  /** The wait cursor's fade [data] (D.xap:2850). */
  waitFade: 0.1,
  /** The layer's projection: near and far [data] (SceneGroups.md, CLayer::Render). */
  near: 0.1,
  far: 1000,
} as const;

/** The wash's alpha lerp: from `from` at `start` to `to` over `fade` seconds. */
export interface Wash { from: number; to: number; start: number; fade: number }

/** The wash alpha at `now`: CLayer's lerper, straight from the alpha it had
 * when the transparency was written to `1 - transparency` over the fade
 * [data] (SceneGroups.md, CLayer::OnSetProperty; straight as CTransform's
 * lerps are). A fade of 0 or less sets it at once. */
export function washAlpha(w: Wash, now: number): number {
  if (w.fade <= 0) return w.to;
  const t = Math.min(1, Math.max(0, (now - w.start) / w.fade));
  return w.from + (w.to - w.from) * t;
}

/** Write a layer's transparency at `now`: the lerp from the alpha it has
 * then (CLayer::OnSetProperty removes the lerper under way first). */
export function setTransparency(w: Wash, transparency: number, now: number): Wash {
  return { from: washAlpha(w, now), to: 1 - transparency, start: now, fade: w.fade };
}

const WASH_VERT = /* glsl */ `
  void main() { gl_Position = vec4(position.xy, 0.0, 1.0); }
`;
const WASH_FRAG = /* glsl */ `
  uniform float alpha;
  void main() { gl_FragColor = vec4(0.0, 0.0, 0.0, alpha); }
`;

/** An overlay layer: its own scene and camera, the wash first in it. */
export interface Layer {
  readonly name: string;
  readonly fade: number;
  readonly viewpoint: Viewpoint;
  readonly scene: THREE.Scene;
  readonly camera: THREE.PerspectiveCamera;
  /** The black wash's alpha, as of the last `advance`. */
  readonly alpha: number;
  /** Shown (its transparency last written below 1): it owns the input. */
  readonly shown: boolean;
  /** The transparency writes: shown at 0.25, hidden at 1. */
  show(now: number): void;
  hide(now: number): void;
  /** Run the wash and the children to the clock. */
  advance(now: number): void;
}

/** A layer over `content`, drawn from `viewpoint`, its wash lerping over `fade`.
 * `tick` runs the content (spinners) to the clock. */
export function createLayer(o: { name: string; fade: number; viewpoint: Viewpoint; content: THREE.Object3D; tick?: (now: number) => void }): Layer {
  const scene = new THREE.Scene();
  scene.name = `${o.name}Layer`;
  const camera = new THREE.PerspectiveCamera(60, 1.5, LAYER.near, LAYER.far);
  const turn = new THREE.Quaternion();
  pose(camera, o.viewpoint, turn);
  camera.quaternion.copy(turn);
  // The wash: screen corners at z 0, black, alpha from the layer (CLayer::Render).
  const washMat = new THREE.ShaderMaterial({
    uniforms: { alpha: { value: 0 } },
    vertexShader: WASH_VERT,
    fragmentShader: WASH_FRAG,
    transparent: true,
    depthTest: false,
    depthWrite: false,
  });
  const washMesh = new THREE.Mesh(new THREE.PlaneGeometry(2, 2), washMat);
  washMesh.name = "wash";
  washMesh.frustumCulled = false;
  washMesh.renderOrder = -1;
  scene.add(washMesh, o.content);
  // Hidden to start: the layer's transparency 1 [data] (D.xap:2636, 2807, 2851).
  let wash: Wash = { from: 0, to: 0, start: 0, fade: o.fade };
  let shown = false;
  let alpha = 0;
  return {
    name: o.name,
    fade: o.fade,
    viewpoint: o.viewpoint,
    scene,
    camera,
    get alpha() { return alpha; },
    get shown() { return shown; },
    show(now) { wash = setTransparency(wash, LAYER.shown, now); shown = true; },
    hide(now) { wash = setTransparency(wash, LAYER.hidden, now); shown = false; },
    advance(now) {
      alpha = washAlpha(wash, now);
      washMat.uniforms.alpha!.value = alpha;
      // CLayer::Render draws nothing at alpha 0.
      scene.visible = alpha > 0;
      if (scene.visible) o.tick?.(now);
    },
  };
}

/** The layers of one scene, drawn after the level in the order added. */
export interface Layers {
  readonly all: readonly Layer[];
  /** The shown layer added last, which takes the input; null for none. */
  readonly owner: Layer | null;
  add(layer: Layer): void;
  get(name: string): Layer | undefined;
  advance(now: number): void;
  /** Draw every layer with a wash over what the renderer holds, with the
   * level's projection: its aspect and how much taller the view is (`lens`). */
  draw(renderer: THREE.WebGLRenderer, aspect: number, tall: number): void;
}

export function createLayers(): Layers {
  const all: Layer[] = [];
  return {
    all,
    get owner() {
      for (let i = all.length - 1; i >= 0; i--) if (all[i]!.shown) return all[i]!;
      return null;
    },
    add(layer) { all.push(layer); },
    get: (name) => all.find((l) => l.name === name),
    advance(now) { for (const l of all) l.advance(now); },
    draw(renderer, aspect, tall) {
      const keep = renderer.autoClear;
      renderer.autoClear = false;
      for (const l of all) {
        if (!l.scene.visible) continue;
        // The layer's fov from its viewpoint, at the level's aspect (CLayer::Render
        // writes the same 1.5 or 1.875 the level has).
        const fov = THREE.MathUtils.radToDeg(2 * Math.atan(Math.tan(l.viewpoint.fov / 2) * tall));
        if (l.camera.fov !== fov || l.camera.aspect !== aspect) {
          l.camera.fov = fov;
          l.camera.aspect = aspect;
          l.camera.updateProjectionMatrix();
        }
        renderer.render(l.scene, l.camera);
      }
      renderer.autoClear = keep;
    },
  };
}
