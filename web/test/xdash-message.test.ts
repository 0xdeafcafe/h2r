import { describe, expect, test } from "bun:test";
import * as THREE from "three";
import { createMessage, type MessageButtons, messageStep, nodeMatrix, openButtons, SWING } from "../src/xdash/message";
import { MESSAGE_PARTS } from "../src/xdash/messageParts";
import { partGeometry } from "../src/xdash/parts";
import { createXdashScene } from "../src/xdash/scene";

// The replica's words are painted on canvases: a stand-in, as only the layout matters here.
const ctx: object = new Proxy({}, { get: (_t, k) => (k === "measureText" ? () => ({ width: 10, actualBoundingBoxAscent: 5, actualBoundingBoxDescent: 1 }) : () => ctx), set: () => true });
(globalThis as { document?: unknown }).document ??= { createElement: () => ({ width: 1, height: 1, getContext: () => ctx, style: {} }) };

describe("the message's buttons (theMessageJoystick)", () => {
  test("each call opens with its buttons and its default", () => {
    expect(openButtons("ask", "yes")).toEqual({ count: 2, current: 0 });
    expect(openButtons("ask", "no")).toEqual({ count: 2, current: 1 });
    expect(openButtons("tell")).toEqual({ count: 1, current: 0 });
    expect(openButtons("block")).toEqual({ count: 0, current: -1 });
  });

  test("left and right move between YES and NO with the scroll beep, and stop at the ends", () => {
    const no: MessageButtons = openButtons("ask", "no");
    const left = messageStep(no, "left");
    expect(left).toEqual({ buttons: { count: 2, current: 0 }, answer: null, cues: ["move"] });
    expect(messageStep(left.buttons, "left")).toEqual({ buttons: left.buttons, answer: null, cues: [] });
    expect(messageStep(left.buttons, "right").buttons.current).toBe(1);
    expect(messageStep(no, "right").cues).toEqual([]);
  });

  test("A answers the highlighted button; B is NO whatever is highlighted", () => {
    const yes = openButtons("ask", "yes");
    expect(messageStep(yes, "select")).toMatchObject({ answer: "yes", cues: ["select", "complete"] });
    expect(messageStep(yes, "back")).toEqual({ buttons: { count: 2, current: 1 }, answer: "no", cues: ["back", "complete"] });
  });

  test("on OK, B is A; a blocking message takes nothing", () => {
    expect(messageStep(openButtons("tell"), "back")).toMatchObject({ answer: "ok", cues: ["select", "complete"] });
    const block = openButtons("block");
    for (const i of ["select", "back", "left", "right"] as const) expect(messageStep(block, i)).toEqual({ buttons: block, answer: null, cues: [] });
  });
});

describe("the message overlay", () => {
  test("every part it places is built", () => {
    for (const key of Object.keys(MESSAGE_PARTS)) {
      const g = partGeometry(key)!;
      expect(g.getAttribute("position").count).toBeGreaterThan(0);
    }
  });

  test("a VRML transform turns its scale by the scale orientation", () => {
    const m = nodeMatrix({ s: [2, 1, 1], so: [0, 0, 1, Math.PI / 2] });
    const v = new THREE.Vector3(0, 1, 0).applyMatrix4(m);
    expect(v.y).toBeCloseTo(2, 5);
    expect(v.x).toBeCloseTo(0, 5);
  });

  test("ask swings the panel in from 1.5 rad over 0.25 s with NO lit; close swings it out with the completion beep", () => {
    const m = createMessage();
    const panel = m.layer.scene.getObjectByName("MessagePanel")!;
    const angle = () => new THREE.Quaternion().setFromRotationMatrix(panel.matrix).angleTo(new THREE.Quaternion());
    m.layer.advance(0);
    expect(angle()).toBeCloseTo(SWING.rest, 3);
    m.ask("Have you saved your sign-in code?", "no", 10);
    expect(m.selected).toBe("no");
    m.layer.advance(10.125);
    expect(angle()).toBeCloseTo(SWING.rest / 2, 3);
    m.layer.advance(10.25);
    expect(angle()).toBeCloseTo(0, 3);
    expect(m.layer.shown).toBe(true);
    expect(m.close(11)).toEqual(["complete"]);
    expect(m.close(11)).toEqual([]);
    m.layer.advance(11.125);
    expect(angle()).toBeCloseTo(SWING.rest / 2, 3);
    expect(m.layer.shown).toBe(false);
    // The wash is clear at 0.25 s, and the layer draws no more.
    m.layer.advance(11.25);
    expect(m.layer.scene.visible).toBe(false);
  });

  test("YES sits left of NO, under the text, on the picture", () => {
    const m = createMessage();
    m.ask("?", "yes", 0);
    const [yes, no] = m.targets(1.5);
    expect(yes!.key).toBe("yes");
    expect(no!.key).toBe("no");
    expect(yes!.box.x1).toBeLessThan(no!.box.x0);
    expect(Math.abs(yes!.box.y0 - no!.box.y0)).toBeLessThan(0.01);
    // ours-ask-default-no.png (720 x 540): YES at 44-51 % across, 71-76 % down.
    expect(yes!.box.x0).toBeCloseTo(0.443, 2);
    expect(yes!.box.y0).toBeCloseTo(0.712, 2);
  });

  test("shown, it owns the scene's input; an answer closes it and gives the input back", () => {
    const x = createXdashScene(["GAMES", "STATS", "PROFILE", "SETTINGS"]);
    x.update(0);
    x.message.tell("Someone already has that gamertag.", 0);
    x.update(1);
    expect(x.layers.owner).toBe(x.message.layer);
    expect(x.move(1)).toBe(false);
    expect(x.message.act("back", 1)).toEqual({ answer: "ok", cues: ["select", "complete"] });
    expect(x.layers.owner).toBeNull();
    x.update(1.3);
    expect(x.move(1)).toBe(true);
  });
});
