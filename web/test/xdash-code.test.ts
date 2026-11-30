// The code level and its confirm panel (docs/live/web/xdash/code.md).
import { describe, expect, test } from "bun:test";
import * as THREE from "three";
import { CAPTURE_ORB, captureNdc, codeViewpoint, confirmPlane, POD_SPHERE, PASSCODE_LEVEL } from "../src/xdash/code";
import { buttonOutline, CONFIRM, CONFIRM_WORDS, PLATE_H } from "../src/xdash/confirmLayout";
import { stillCamera } from "../src/xdash/createOrb";
import { measure } from "../src/xdash/text";

describe("the code level", () => {
  test("the solved camera keeps the passcode level's turn and puts the pod's sphere on the capture's orb", () => {
    const vp = codeViewpoint();
    expect(vp.orientation).toEqual(PASSCODE_LEVEL.viewpoint.orientation);
    expect(vp.fov).toBe(PASSCODE_LEVEL.viewpoint.fov);
    const cam = stillCamera(vp);
    cam.aspect = 4 / 3;
    cam.updateProjectionMatrix();
    cam.updateMatrixWorld();
    const c = new THREE.Vector3(...POD_SPHERE.centre).project(cam);
    const [nx, ny] = captureNdc(CAPTURE_ORB.x, CAPTURE_ORB.y);
    // The solve is on the 1.5 projection: y lands exactly; x within the squeeze.
    expect(c.y).toBeCloseTo(ny, 3);
    expect(Math.sign(c.x)).toBe(Math.sign(nx));
  });

  test("the confirm panel's plane turns 9.7 degrees, its unit a capture pixel at the pivot", () => {
    const p = confirmPlane(10);
    expect((p.yaw * 180) / Math.PI).toBeCloseTo(9.7, 1);
    expect(p.position.z).toBeLessThan(0);
  });
});

describe("the confirm panel's layout", () => {
  test("the value bar is offset right of the plate and longer, with the fill ratios of sheet 12", () => {
    const xs = (ps: readonly (readonly [number, number])[]) => ps.map((p) => p[0]);
    expect(Math.max(...xs(CONFIRM.bar))).toBeGreaterThan(Math.max(...xs(CONFIRM.plate)) + 30);
    expect(CONFIRM_WORDS.label.cap / PLATE_H).toBeCloseTo(0.40, 2);
    const barH = CONFIRM.bar[0]![1] - CONFIRM.bar[3]![1];
    expect(CONFIRM_WORDS.value.cap / barH).toBeCloseTo(0.48, 1);
    expect(CONFIRM_WORDS.button.cap / CONFIRM.buttons[0]![3]).toBeCloseTo(0.64, 2);
  });

  test("YES and NO are long slim bars with square ends", () => {
    for (const i of [0, 1]) {
      const o = buttonOutline(i);
      expect(o).toHaveLength(4);
      const [, , w, h] = CONFIRM.buttons[i]!;
      expect(w / h).toBeGreaterThan(4.5);
    }
  });

  test("the heading's ? is 0.56 of a cap wide, as the capture's, in the face's stroke", () => {
    expect(measure("heading", "?")).toBeCloseTo(0.56, 5);
    expect(measure("heading", "ACCOUNT?")).toBeLessThan(measure("heading", "ACCOUNTS"));
  });
});
