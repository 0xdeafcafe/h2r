// The page's input for the lifted game (docs/runtime/web-runtime/web-runtime.md,
// "Input"). A worker has no Gamepad API and sees no key or mouse events, so
// the page reads them and posts them to the game worker, which hands them
// to the runtime before each step: each pad as `h2rt_pad`'s words, keys by
// their DOM `code`, mouse buttons and pointer-lock motion as they come. The
// runtime's keyboard (the host's bindings) merges over the first pad.
//
// Input reaches the game only while it has focus (`gameFocused`): the tab
// shown, the window focused and focus on the game, not on the page's own
// panel. Out of focus a connected pad reports at rest, so the game sees no
// pad come or go, and the keys and buttons held are let go.

/** `h2rt_pad`'s words for one port: wButtons, the eight analog bytes (A, B,
 * X, Y, Black, White, left and right trigger) as two little-endian words,
 * and each stick as x in the low 16 bits and y (up) in the high. */
export type PadWords = readonly [buttons: number, analogLo: number, analogHi: number, left: number, right: number];

/** The controller ports the runtime fills. */
export const PORTS = 4;

/** A connected pad at rest. */
export const AT_REST: PadWords = [0, 0, 0, 0, 0];

/** XINPUT_GAMEPAD::wButtons bits. */
const DPAD_UP = 0x1, DPAD_DOWN = 0x2, DPAD_LEFT = 0x4, DPAD_RIGHT = 0x8;
const START = 0x10, BACK = 0x20, LEFT_THUMB = 0x40, RIGHT_THUMB = 0x80;

/** What `padWords` reads of a `Gamepad`. */
export interface PadLike {
  /** The browser's name for it: the runtime picks the button icons by it. */
  readonly id?: string;
  readonly buttons: readonly { readonly value: number; readonly pressed: boolean }[];
  readonly axes: readonly number[];
}

const byte = (v: number) => Math.max(0, Math.min(255, Math.round(v * 255)));
const axis = (v: number) => Math.max(-32768, Math.min(32767, Math.round(v * 32767))) & 0xffff;
const stick = (x: number, y: number) => (axis(x) | (axis(-y) << 16)) >>> 0;

/** A pad in the browser's standard mapping as an Xbox report: face buttons
 * and triggers by pressure, LB as White and RB as Black (the host's
 * keyboard bindings' bumpers), Back, Start, the stick clicks and the d-pad
 * as bits. The browser's y axes point down; the Xbox's up. */
export function padWords(pad: PadLike): PadWords {
  const value = (i: number) => {
    const b = pad.buttons[i];
    // The pressure where the pad has one; a digital button's value is 0.
    return b ? (b.value > 0 ? b.value : b.pressed ? 1 : 0) : 0;
  };
  const bit = (i: number, mask: number) => (value(i) >= 0.5 ? mask : 0);
  const buttons =
    bit(12, DPAD_UP) | bit(13, DPAD_DOWN) | bit(14, DPAD_LEFT) | bit(15, DPAD_RIGHT) |
    bit(9, START) | bit(8, BACK) | bit(10, LEFT_THUMB) | bit(11, RIGHT_THUMB);
  // A, B, X, Y, Black (RB), White (LB), left and right trigger.
  const analog = [0, 1, 2, 3, 5, 4, 6, 7].map((i) => byte(value(i)));
  const word = ([b0 = 0, b1 = 0, b2 = 0, b3 = 0]: number[]) => (b0 | (b1 << 8) | (b2 << 16) | (b3 << 24)) >>> 0;
  const a = (i: number) => pad.axes[i] ?? 0;
  return [buttons, word(analog.slice(0, 4)), word(analog.slice(4)), stick(a(0), a(1)), stick(a(2), a(3))];
}

/** Whether a pad is a PlayStation pad, by its browser's name: Sony's USB
 * vendor (`Vendor: 054c` in Chrome, `054c-...` in Firefox) or its name, as
 * the runtime tells one (crates/platform/input/src/active.rs, `pad_kind`). */
export function playStation(id: string | undefined): boolean {
  const n = (id ?? "").toLowerCase();
  if (n.includes("vendor: 28de") || n.startsWith("28de-") || n.includes("steam controller")) return false;
  return n.includes("vendor: 054c") || n.startsWith("054c-") || ["dualshock", "dualsense", "playstation", "sony", "ps4", "ps5"].some((s) => n.includes(s));
}

/** The keys (DOM `code`) that switch the room's views while the game plays
 * on its TV (Home.tsx): Tab, and the key left of 1 (` or ~). Tab is the
 * game's Back in the host's default bindings; while the room takes it the
 * game does not see it. */
export const VIEW_KEYS: readonly string[] = ["Tab", "Backquote"];

/** The button that switches the room's views while the game plays on its
 * TV (Home.tsx): the touchpad's click on a PlayStation pad (standard
 * mapping 17), View or Back on any other (8). */
export const viewButton = (pad: PadLike): number => (playStation(pad.id) ? 17 : 8);

/** The browser's pads on the runtime's ports: connected ones in order,
 * the first four. `null` is an empty port. Out of focus each reports at
 * rest. With `viewTaken` (the room's views take their button, Home.tsx),
 * a pad's `viewButton` never reaches the game: Back on a pad that is not a
 * PlayStation pad. */
export function portReports(pads: readonly (PadLike | null)[], focused: boolean, viewTaken = false): (PadWords | null)[] {
  const report = (p: PadLike): PadWords => {
    const w = padWords(p);
    return viewTaken && viewButton(p) === 8 ? [w[0] & ~BACK, w[1], w[2], w[3], w[4]] : w;
  };
  const ports: (PadWords | null)[] = pads.filter((p): p is PadLike => p != null).slice(0, PORTS).map((p) => (focused ? report(p) : AT_REST));
  while (ports.length < PORTS) ports.push(null);
  return ports;
}

/** Each port's pad's name, the browser's `Gamepad.id` (`null` for an
 * empty port), in `portReports`' order: the runtime tells a PlayStation
 * pad by it, and shows its button icons. */
export function portNames(pads: readonly (PadLike | null)[]): (string | null)[] {
  const names = pads.filter((p): p is PadLike => p != null).slice(0, PORTS).map((p) => p.id ?? null);
  while (names.length < PORTS) names.push(null);
  return names;
}

/** Whether input goes to the game: the tab shown, the window focused, and
 * focus on the game (its canvas, nothing, or the mouse captured), not on
 * a control of the page's own. */
export function gameFocused(doc: Pick<Document, "visibilityState" | "hasFocus" | "activeElement" | "body" | "pointerLockElement">, canvas: Element): boolean {
  if (doc.visibilityState !== "visible" || !doc.hasFocus()) return false;
  if (doc.pointerLockElement === canvas) return true;
  const active = doc.activeElement;
  return active == null || active === canvas || active === doc.body;
}

/** One input event for the worker, in order: a key by its DOM `code`, or a
 * mouse button by its DOM `button`. */
export type InputEvent = { kind: "key"; code: string; down: boolean } | { kind: "button"; button: number; down: boolean };

/** What the page posts once a frame: the ports' reports, the events since
 * the last post, and the pointer-lock motion summed over them. */
export interface FrameInput {
  pads: (PadWords | null)[];
  /** Each port's pad's name (`portNames`). */
  names: (string | null)[];
  events: InputEvent[];
  dx: number;
  dy: number;
  /** Focus was lost since the last post: the runtime lets go of
   * everything (`h2rt_input_release`) after these events. */
  released: boolean;
}

/** The keys and buttons the page has passed down and not up, so losing
 * focus can let go of exactly those. */
export class Held {
  private keys = new Set<string>();
  private buttons = new Set<number>();
  private events: InputEvent[] = [];
  private dx = 0;
  private dy = 0;
  private released = false;

  key(code: string, down: boolean): void {
    if (down === this.keys.has(code)) return;
    if (down) this.keys.add(code);
    else this.keys.delete(code);
    this.events.push({ kind: "key", code, down });
  }

  button(button: number, down: boolean): void {
    if (down === this.buttons.has(button)) return;
    if (down) this.buttons.add(button);
    else this.buttons.delete(button);
    this.events.push({ kind: "button", button, down });
  }

  motion(dx: number, dy: number): void {
    this.dx += dx;
    this.dy += dy;
  }

  /** Focus lost: every held key and button up, motion dropped. */
  release(): void {
    for (const code of this.keys) this.events.push({ kind: "key", code, down: false });
    for (const button of this.buttons) this.events.push({ kind: "button", button, down: false });
    this.keys.clear();
    this.buttons.clear();
    this.dx = this.dy = 0;
    this.released = true;
  }

  /** This frame's events and motion, taken. */
  take(pads: (PadWords | null)[], names: (string | null)[] = []): FrameInput {
    const frame = { pads, names, events: this.events, dx: this.dx, dy: this.dy, released: this.released };
    this.events = [];
    this.dx = this.dy = 0;
    this.released = false;
    return frame;
  }
}

/** The kind of input the visitor used last, for the page's own prompts
 * (Home.tsx): a key or the mouse, a pad, or a touch. Inside the game the
 * runtime makes the same choice for its button prompts (input::active). */
export type Device = "keys" | "pad" | "touch";

/** The device a page event says the visitor is on: a touch pointer is
 * touch, any other pointer or a key the keys. (The page reads pads by
 * polling; a pressed button is the pad.) */
export function deviceOf(e: { type: string; pointerType?: string }): Device {
  return e.type.startsWith("pointer") && e.pointerType === "touch" ? "touch" : "keys";
}

/** The device to assume before any input: touch where every pointer is coarse, else the keys. */
export function firstDevice(media: (query: string) => boolean): Device {
  return media("(any-pointer: fine)") || !media("(pointer: coarse)") ? "keys" : "touch";
}

const PROMPTS: Record<Device, Record<"start" | "skip", string>> = {
  keys: { start: "Press Space to start", skip: "Press Space to skip" },
  pad: { start: "Press start", skip: "Press start to skip" },
  touch: { start: "Tap to start", skip: "Tap to skip" },
};

/** The page's prompt to start (the idle room) or to skip (the intro
 * movie), worded for the device used last. */
export const prompt = (device: Device, what: "start" | "skip"): string => PROMPTS[device][what];
