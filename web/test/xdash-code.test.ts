// The code level and its confirm panel (docs/live/web/xdash/code.md).
import { describe, expect, test } from "bun:test";
import * as THREE from "three";
import { arriveButton, CAPTURE_ORB, CODE_BUTTONS, captureNdc, codeValue, codeViewpoint, confirmPlane, MASKED, POD_SPHERE, PASSCODE_LEVEL, signInCodeView } from "../src/xdash/code";
import { qrEncode } from "../src/lib/qr";
import { QR, qrLayout } from "../src/xdash/createOrb";
import { measureData } from "../src/xdash/kit";
import { buttonOutline, buttonRow, CONFIRM, CONFIRM_WORDS, PLATE_H } from "../src/xdash/confirmLayout";
import { stillCamera } from "../src/xdash/createOrb";
import { BODY_CAP, layoutBody, measure } from "../src/xdash/text";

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

describe("SIGN-IN CODE", () => {
  const code = { code: "123-456", revealed: true, left: 17, qr: null };

  test("the value bar reads the code in two groups and the seconds, or the mask", () => {
    expect(codeValue(code)).toBe("123 456  17s");
    expect(codeValue({ ...code, left: null })).toBe("123 456");
    expect(codeValue({ ...code, revealed: false })).toBe(MASKED);
    expect(codeValue({ ...code, code: null, note: "NOT SET UP" })).toBe("NOT SET UP");
  });

  test("its words: SIGN-IN CODE, CODE, SHOW, COPY (COPIED after a copy), APP and NEW, each with its hint", () => {
    const v = signInCodeView(code, 1);
    expect([v.heading, v.label, ...v.buttons]).toEqual(["SIGN-IN CODE", "CODE", ...CODE_BUTTONS]);
    expect(v.hints).toHaveLength(4);
    expect(v.hints[1]).toBe("Keep this code. It's how you sign in on another device.");
    expect(v.hints[2]).toBe("Add your code to an authenticator app.");
    expect(v.hints[3]).toBe("Make a new code. The old one stops working.");
    expect(signInCodeView({ ...code, code: null, note: "NOT SET UP" }, 3).hints[3]).toBe("Set up a code to sign in on another device.");
    expect(signInCodeView({ ...code, copied: true }, 1).buttons[1]).toBe("COPIED");
    expect(arriveButton(true)).toBe(1);
    expect(arriveButton(false)).toBe(0);
  });

  test("APP's setup: the secret in groups of four in the hint, within its three lines", () => {
    const secret = "ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
    const hint = signInCodeView({ ...code, qr: "otpauth://totp/x", secret }, 2).hints[2]!;
    expect(hint).toBe("Scan the orb, or type ABCD EFGH IJKL MNOP QRST UVWX YZ23 4567");
    const W = CONFIRM_WORDS.hint;
    expect(layoutBody(hint, (W.wrap / W.cap) * BODY_CAP, measureData).length).toBeLessThanOrEqual(3);
  });

  test("the four short buttons share YES and NO's row: same ends, gap and height [derived]", () => {
    const four = buttonRow(4), two = buttonRow(2);
    expect(four[0]![0]).toBeCloseTo(two[0]![0], 6);
    expect(four[3]![0] + four[3]![2]).toBeCloseTo(two[1]![0] + two[1]![2], 6);
    expect(four[1]![0] - (four[0]![0] + four[0]![2])).toBeCloseTo(two[1]![0] - (two[0]![0] + two[0]![2]), 6);
    expect(four[0]![2]).toBeCloseTo(37.95, 2);
    for (const b of four) expect([b[1], b[3]]).toEqual([two[0]![1], two[0]![3]]);
    // Every word fits its short button, COPIED the longest.
    for (const s of ["SHOW", "COPY", "COPIED", "APP", "NEW"]) expect(measureData(s) * CONFIRM_WORDS.button.cap).toBeLessThan(four[0]![2]);
  });

  test("the longest value fits its bar", () => {
    // The bar's inner width at the value's cap, in caps of the data face.
    const xs = CONFIRM.bar.map((p) => p[0]);
    const inner = Math.max(...xs) - Math.min(...xs) - 2 * CONFIRM_WORDS.value.cap;
    for (const s of ["123 456  30s", MASKED, "UNAVAILABLE"]) expect(measureData(s) * CONFIRM_WORDS.value.cap).toBeLessThan(inner);
  });

  test("the QR fits the disc, its modules big enough to scan", () => {
    const uri = "otpauth://totp/h2%20live:ABCDEFGHIJKLMNO?secret=JBSWY3DPEHPK3PXPJBSWY3DPEHPK3PXP&issuer=h2%20live&algorithm=SHA1&digits=6&period=30";
    const q = qrEncode(uri, "L");
    // The plate, rim included, inside the square the disc holds: its side
    // at most root 2 radii.
    const { code, plate, whole } = qrLayout(q.size);
    expect((QR.side * plate) / code).toBeLessThanOrEqual(Math.SQRT2);
    // A module of the capture's orb at 942 px tall (the glass's 58 of 415 px):
    // at least 3 px.
    const r = (CAPTURE_ORB.glass / 415) * 942;
    expect((QR.side * r) / code).toBeGreaterThan(3);
    // The rim and halo are whole texels at 16 a module, so module edges land
    // on texel edges.
    for (const m of [QR.frame, QR.halo, whole - plate]) expect((m * 16) % 1).toBe(0);
  });

  test("the QR's field and modules keep a reader's contrast", () => {
    const lum = (c: readonly number[]) => {
      const [r, g, b] = c.map((v) => { const s = v / 255; return s <= 0.03928 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4; });
      return 0.2126 * r! + 0.7152 * g! + 0.0722 * b!;
    };
    // Dark modules on a light field (some readers refuse the inverse), at
    // least 7:1.
    expect(lum(QR.field)).toBeGreaterThan(lum(QR.module));
    expect((lum(QR.field) + 0.05) / (lum(QR.module) + 0.05)).toBeGreaterThan(7);
  });
});
