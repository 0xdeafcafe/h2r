import { expect, test } from "bun:test";
import { AT_REST, Held, deviceOf, firstDevice, gameFocused, padWords, portNames, portReports, prompt, wheelNotches, type PadLike } from "../../src/halo2/pageInput";

/** A standard-mapping pad with `pressed` button indices held fully and `axes`. */
const pad = (pressed: number[] = [], axes: number[] = [0, 0, 0, 0], values: Record<number, number> = {}): PadLike => ({
  buttons: Array.from({ length: 17 }, (_, i) => {
    const value = values[i] ?? (pressed.includes(i) ? 1 : 0);
    return { value, pressed: value >= 0.5 };
  }),
  axes,
});

test("a pad at rest is an Xbox pad at rest", () => {
  expect(padWords(pad())).toEqual([0, 0, 0, 0, 0]);
});

test("face buttons, bumpers and triggers land in their analog bytes", () => {
  // A, B, X, Y in the low word, a byte each.
  expect(padWords(pad([0]))[1]).toBe(0xff);
  expect(padWords(pad([3]))[1]).toBe(0xff000000);
  // RB is Black (byte 4), LB White (byte 5), as the host's keyboard binds them.
  expect(padWords(pad([5]))[2]).toBe(0xff);
  expect(padWords(pad([4]))[2]).toBe(0xff00);
  // Triggers by pressure.
  expect(padWords(pad([], undefined, { 6: 0.5 }))[2]).toBe(128 << 16);
  expect(padWords(pad([7]))[2]).toBe(0xff000000);
});

test("the d-pad, Start, Back and stick clicks are wButtons bits", () => {
  expect(padWords(pad([12, 15]))[0]).toBe(0x1 | 0x8);
  expect(padWords(pad([9, 8]))[0]).toBe(0x10 | 0x20);
  expect(padWords(pad([10, 11]))[0]).toBe(0x40 | 0x80);
});

test("sticks are x low, y high, with the browser's down turned to the Xbox's up", () => {
  const [, , , left, right] = padWords(pad([], [1, -1, -1, 1]));
  expect(left & 0xffff).toBe(32767);
  expect((left >>> 16) << 16 >> 16).toBe(32767);
  expect(((right & 0xffff) << 16) >> 16).toBe(-32767);
  expect((right >>> 16) << 16 >> 16).toBe(-32767);
});

test("connected pads take the free ports in order, and rest out of focus", () => {
  const ports = portReports([null, pad([0]), null, pad([1])], true);
  expect(ports.length).toBe(4);
  expect(ports[0]?.[1]).toBe(0xff);
  expect(ports[1]?.[1]).toBe(0xff00);
  expect(ports[2]).toBeNull();
  expect(portReports([pad([0])], false)).toEqual([AT_REST, null, null, null]);
});

const doc = (over: Partial<Record<"visibilityState" | "activeElement" | "pointerLockElement", unknown>> & { focus?: boolean }) =>
  ({
    visibilityState: "visible",
    hasFocus: () => over.focus ?? true,
    activeElement: null,
    body: "body",
    pointerLockElement: null,
    ...over,
  }) as unknown as Document;

test("input goes to the game only with the tab shown, the window and the game focused", () => {
  const canvas = "canvas" as unknown as Element;
  expect(gameFocused(doc({ activeElement: canvas }), canvas)).toBe(true);
  expect(gameFocused(doc({ activeElement: "body" }), canvas)).toBe(true);
  expect(gameFocused(doc({ activeElement: "button" }), canvas)).toBe(false);
  expect(gameFocused(doc({ activeElement: "button", pointerLockElement: canvas }), canvas)).toBe(true);
  expect(gameFocused(doc({ focus: false, activeElement: canvas }), canvas)).toBe(false);
  expect(gameFocused(doc({ visibilityState: "hidden", activeElement: canvas }), canvas)).toBe(false);
});

test("the wheel is counted in notches, up for more, and dropped on focus loss", () => {
  expect(wheelNotches({ deltaY: -100, deltaMode: 0 })).toBe(1);
  expect(wheelNotches({ deltaY: 3, deltaMode: 1 })).toBe(-1);
  expect(wheelNotches({ deltaY: 0, deltaMode: 0 })).toBe(0);
  const h = new Held();
  h.wheel(1);
  h.wheel(0.5);
  expect(h.take([]).wheel).toBe(1.5);
  h.wheel(1);
  h.release();
  expect(h.take([]).wheel).toBe(0);
});

test("held keys and buttons pass once each way and let go on focus loss", () => {
  const h = new Held();
  h.key("KeyW", true);
  h.key("KeyW", true);
  h.button(0, true);
  h.motion(3, -2);
  h.motion(1, 1);
  const first = h.take([]);
  expect(first.events).toEqual([
    { kind: "key", code: "KeyW", down: true },
    { kind: "button", button: 0, down: true },
  ]);
  expect([first.dx, first.dy, first.released]).toEqual([4, -1, false]);
  h.motion(5, 5);
  h.release();
  const lost = h.take([]);
  expect(lost.events).toEqual([
    { kind: "key", code: "KeyW", down: false },
    { kind: "button", button: 0, down: false },
  ]);
  expect([lost.dx, lost.dy, lost.released]).toEqual([0, 0, true]);
  expect(h.take([]).events).toEqual([]);
  h.key("KeyW", false);
  expect(h.take([]).events).toEqual([]);
});

test("each port's name is its pad's id, in the ports' order", () => {
  const ps = { ...pad(), id: "054c-0ce6-Wireless Controller" };
  expect(portNames([null, ps, pad()])).toEqual(["054c-0ce6-Wireless Controller", null, null, null]);
});

test("the page's prompts name what the device in use presses", () => {
  expect(prompt("keys", "start")).toBe("Press Space to start");
  expect(prompt("keys", "skip")).toBe("Press Space to skip");
  expect(prompt("pad", "start")).toBe("Press start");
  expect(prompt("pad", "skip")).toBe("Press start to skip");
  expect(prompt("touch", "start")).toBe("Tap to start");
  expect(prompt("touch", "skip")).toBe("Tap to skip");
});

test("the last input picks the device: a touch is touch, a mouse or a key the keys", () => {
  expect(deviceOf({ type: "pointerdown", pointerType: "touch" })).toBe("touch");
  expect(deviceOf({ type: "pointermove", pointerType: "mouse" })).toBe("keys");
  expect(deviceOf({ type: "pointerdown", pointerType: "pen" })).toBe("keys");
  expect(deviceOf({ type: "keyup" })).toBe("keys");
});

test("before any input, a touch-only device is touch and anything with a fine pointer the keys", () => {
  const media = (fine: boolean, coarse: boolean) => (q: string) => (q === "(any-pointer: fine)" ? fine : q === "(pointer: coarse)" ? coarse : false);
  expect(firstDevice(media(false, true))).toBe("touch");
  expect(firstDevice(media(true, true))).toBe("keys");
  expect(firstDevice(media(true, false))).toBe("keys");
  expect(firstDevice(media(false, false))).toBe("keys");
});
