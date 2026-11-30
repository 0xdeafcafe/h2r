import { describe, expect, test } from "bun:test";
import * as THREE from "three";
import { createLayer, createLayers, LAYER, setTransparency, washAlpha, type Wash } from "../src/xdash/layer";
import { ASPECT, createXdashScene } from "../src/xdash/scene";
import { createWaitCursor, createWaitLayer, spinAngle, WAIT_SCENE, WAIT_VIEWPOINT } from "../src/xdash/wait";

// The replica's words are painted on canvases: a stand-in, as only the input matters here.
const ctx: object = new Proxy({}, { get: (_t, k) => (k === "measureText" ? () => ({ width: 10, actualBoundingBoxAscent: 5, actualBoundingBoxDescent: 1 }) : () => ctx), set: () => true });
(globalThis as { document?: unknown }).document ??= { createElement: () => ({ width: 1, height: 1, getContext: () => ctx, style: {} }) };

const hidden = (fade: number): Wash => ({ from: 0, to: 0, start: 0, fade });

describe("the layer's wash", () => {
  test("shown, it lerps from clear to black at 0.75 over 0.25 s", () => {
    const w = setTransparency(hidden(LAYER.fade), LAYER.shown, 10);
    expect(washAlpha(w, 10)).toBe(0);
    expect(washAlpha(w, 10.125)).toBeCloseTo(0.375, 6);
    expect(washAlpha(w, 10.25)).toBeCloseTo(0.75, 6);
    expect(washAlpha(w, 12)).toBeCloseTo(0.75, 6);
  });

  test("the wait cursor's lerps over 0.1 s, both ways", () => {
    const shown = setTransparency(hidden(LAYER.waitFade), LAYER.shown, 0);
    expect(washAlpha(shown, 0.05)).toBeCloseTo(0.375, 6);
    expect(washAlpha(shown, 0.1)).toBeCloseTo(0.75, 6);
    const gone = setTransparency(shown, LAYER.hidden, 1);
    expect(washAlpha(gone, 1)).toBeCloseTo(0.75, 6);
    expect(washAlpha(gone, 1.05)).toBeCloseTo(0.375, 6);
    expect(washAlpha(gone, 1.1)).toBe(0);
  });

  test("a write part way runs from where the alpha is", () => {
    const shown = setTransparency(hidden(LAYER.fade), LAYER.shown, 0);
    const gone = setTransparency(shown, LAYER.hidden, 0.125);
    expect(washAlpha(gone, 0.125)).toBeCloseTo(0.375, 6);
    expect(washAlpha(gone, 0.25)).toBeCloseTo(0.1875, 6);
    expect(washAlpha(gone, 0.375)).toBe(0);
  });

  test("a layer draws only while its wash is above 0, and owns the input while shown", () => {
    const layers = createLayers();
    const a = createLayer({ name: "a", fade: LAYER.fade, viewpoint: WAIT_VIEWPOINT, content: new THREE.Group() });
    const b = createWaitLayer();
    layers.add(a); layers.add(b);
    layers.advance(0);
    expect(a.scene.visible).toBe(false);
    expect(layers.owner).toBeNull();
    a.show(0); b.show(0);
    expect(layers.owner).toBe(b);
    layers.advance(0.05);
    expect(b.alpha).toBeCloseTo(0.375, 6);
    expect(a.alpha).toBeCloseTo(0.15, 6);
    b.hide(1);
    expect(layers.owner).toBe(a);
    layers.advance(1.05);
    expect(b.scene.visible).toBe(true);
    layers.advance(1.1);
    expect(b.scene.visible).toBe(false);
  });
});

describe("the wait cursor", () => {
  test("turns once in 2.4 s (25 rpm)", () => {
    expect(spinAngle(0)).toBe(0);
    expect(spinAngle(0.6)).toBeCloseTo(Math.PI / 2, 6);
    expect(spinAngle(2.4 + 1.2)).toBeCloseTo(Math.PI, 6);
  });

  test("its eight segments make one ring about the spinner's axis, 9.26 to 27.61 across", () => {
    const c = createWaitCursor();
    c.advance(0);
    const anim = c.spinner.children[0]!;
    const radii: number[] = [];
    const angles: number[] = [];
    for (const m of anim.children as THREE.Mesh[]) {
      const pos = m.geometry.getAttribute("position");
      let cx = 0, cy = 0;
      for (let i = 0; i < pos.count; i++) {
        const v = new THREE.Vector3().fromBufferAttribute(pos, i).applyMatrix4(m.matrix);
        radii.push(Math.hypot(v.x, v.y));
        cx += v.x; cy += v.y;
      }
      angles.push(Math.atan2(cy, cx));
    }
    expect(Math.min(...radii)).toBeCloseTo(9.26, 1);
    expect(Math.max(...radii)).toBeCloseTo(27.61, 1);
    // A segment every 45 degrees.
    const steps = angles.map((a, i) => ((angles[(i + 1) % 8]! - a + 4 * Math.PI) % (2 * Math.PI)));
    for (const s of steps) expect(Math.min(s, 2 * Math.PI - s)).toBeCloseTo(Math.PI / 4, 1);
  });

  test("lands low and right of centre, where the retail capture has it", () => {
    // spinner-retail.png (1288x942): the ring's centre at (643, 820), about
    // 38 px out to the ring's edge [capture, by its pixels].
    const layer = createWaitLayer();
    layer.camera.aspect = ASPECT;
    layer.camera.updateProjectionMatrix();
    layer.scene.updateMatrixWorld(true);
    layer.camera.updateMatrixWorld();
    const centre = new THREE.Vector3(...WAIT_SCENE.root.t).project(layer.camera);
    const edge = new THREE.Vector3(WAIT_SCENE.root.t[0], WAIT_SCENE.root.t[1] + 27.61 * WAIT_SCENE.root.s, 0).project(layer.camera);
    const px = (v: THREE.Vector3) => [((v.x + 1) / 2) * 1288, ((1 - v.y) / 2) * 942];
    const [x, y] = px(centre), [, ey] = px(edge);
    expect(Math.abs(x! - 643)).toBeLessThan(8);
    expect(Math.abs(y! - 820)).toBeLessThan(8);
    expect(Math.abs(y! - ey! - 38)).toBeLessThan(5);
  });
});

describe("the scene with a layer shown", () => {
  test("the level gets no input and the camera stays", () => {
    const x = createXdashScene(["GAMES", "STATS", "PROFILE", "SETTINGS"]);
    x.update(0);
    const wait = x.layers.get("wait")!;
    wait.show(0);
    x.update(1);
    expect(x.move(1)).toBe(false);
    expect(x.pods()).toEqual([]);
    const at = x.camera.position.clone();
    x.goTo("games");
    x.update(3);
    expect(x.screen).toBe("menu");
    expect(x.camera.position.distanceTo(at)).toBeLessThan(1);
    expect(x.games().act("down", 3)).toEqual({ kind: "none" });
    wait.hide(3);
    x.update(3.2);
    expect(x.move(1)).toBe(true);
  });
});
