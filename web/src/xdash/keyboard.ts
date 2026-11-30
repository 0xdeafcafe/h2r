// The on-screen keyboard (docs/live/web/xdash/overlays.md, "Overlays"): retail's
// theKeyboardLayer (x_default.xap:2630-2660) over `keyboard.xip`'s scene, the
// script that shows and closes it (ShowKeyboard, CloseKeyboard: 2662-2800)
// and the engine's Keyboard node that it drives (Theseus Keyboard.md and
// keyboard_node.cpp): a 5 x 11 grid on three pages, the highlight's wrap
// rules, the 31-character edit string with its cursor, and the pad map
// (keyboard.xip default.xap:5-113). The keyboard grows from nothing over its
// 0.25 s fade. The parts are keyboardParts.ts's numbers; no retail mesh ships
// (THIRD_PARTIES.md).
//
// The typed text is the model's (`KeyboardState`). The page's hidden input
// (web/src/dash/keyboardInput.ts) mirrors into it with `mirror`, and
// `onChange` reports every edit the 3D keys make so the input can follow;
// `lineBox` and `caretAt` place the input over the edit line.

import * as THREE from "three";
import { falloff, type Falloff } from "./falloff";
import { createFilesMaterials } from "./filesMaterials";
import { dataText, measureData } from "./kit";
import { KEYBOARD_FRAME, KEYBOARD_KEYS, KEYBOARD_MASKS, type KeyboardNode } from "./keyboardParts";
import { createLayer, LAYER, type Layer } from "./layer";
import type { V3, V4 } from "./layout";
import { patch } from "./level";
import { nodeMatrix } from "./message";
import { partGeometry } from "./parts";
import type { Box, Viewpoint } from "./scene";
import { BODY_CAP, textMesh } from "./text";

// ---- the grid (Keyboard.md "The grids"; keyboard_node.cpp s_western*) ----

/** The function key codes [data] (Keyboard.md, codes 1 to 10; 11 to 14 are
 * the Japanese grid's). Any other cell types itself. */
export const KC = { shift: 1, caps: 2, alphabet: 3, symbols: 4, accents: 5, left: 6, right: 7, backspace: 8, done: 9, space: 10 } as const;
export type Cell = number | string;

export const ROWS = 5;
export const COLS = 11;
/** The edit buffer's length [data] (Keyboard.md: 32 WCHARs, 31 typed). */
export const EDIT_MAX = 31;

const chars = (s: string) => [...s];
const fourOf = (c: number) => [c, c, c, c];
const sixOf = (c: number) => [c, c, c, c, c, c];
const BOTTOM = (page: number): Cell[] => [page, ...sixOf(KC.space), KC.left, KC.left, KC.right, KC.right];

/** The three western pages, 55 cells each, row by row [data]
 * (keyboard_node.cpp:60-91; 5960 at 0x000211b8, 0x00021228, 0x00021298). */
export const PAGES: readonly (readonly Cell[])[] = [
  [
    KC.done, ...chars("1234567890"),
    KC.shift, ...chars("abcdefghij"),
    KC.caps, ...chars("klmnopqrst"),
    KC.accents, ...chars("uvwxyz"), ...fourOf(KC.backspace),
    ...BOTTOM(KC.symbols),
  ],
  [
    KC.done, ...chars("()&_^%\\/@#"),
    KC.shift, ...chars("[]$£€¥;:'\""),
    KC.caps, ...chars("<>?!¿¡-*+="),
    KC.accents, ...chars("{}«»,."), ...fourOf(KC.backspace),
    ...BOTTOM(KC.alphabet),
  ],
  [
    KC.done, ...chars("1234567890"),
    KC.shift, ...chars("àáâäèéêëìí"),
    KC.caps, ...chars("îïòóôõùúûü"),
    KC.alphabet, ...chars("ýÿçßñæ"), ...fourOf(KC.backspace),
    ...BOTTOM(KC.symbols),
  ],
];

/** The function keys' words [data] (Keyboard.md, the code table). */
export const KEY_WORDS: Record<number, string> = {
  [KC.shift]: "SHIFT", [KC.caps]: "CAPS LOCK", [KC.alphabet]: "ALPHABET", [KC.symbols]: "SYMBOLS", [KC.accents]: "ACCENTS",
  [KC.left]: "<", [KC.right]: ">", [KC.backspace]: "BACKSPACE", [KC.done]: "DONE", [KC.space]: "SPACE",
};

/** 5960's CharUpperW over the keys it can see [data] (keyboard_node.cpp
 * UpperKey): a to z and the Latin-1 accents up 0x20 (not the division sign),
 * y diaeresis to U+0178; sharp s and the symbols stay. */
export function upperKey(c: string): string {
  const n = c.charCodeAt(0);
  if ((n >= 0x61 && n <= 0x7a) || (n >= 0xe0 && n <= 0xfe && n !== 0xf7)) return String.fromCharCode(n - 0x20);
  if (n === 0xff) return "Ÿ";
  return c;
}

/** The word a cell shows: its function key's, or its character, upper case
 * when caps and shift disagree (CKeyboard::Render). */
export function cellLabel(cell: Cell, s: { caps: boolean; shift: boolean }): string {
  if (typeof cell === "number") return KEY_WORDS[cell] ?? "";
  return s.caps !== s.shift ? upperKey(cell) : cell;
}

/** The key nodes' first cells: a run of one key across cells is one node
 * (45 nodes for 55 cells; Keyboard.md, Render). */
export const NODE_CELLS: readonly number[] = PAGES[0]!.flatMap((c, i, g) => (i > 0 && g[i - 1] === c ? [] : [i]));

/** The node a highlighted cell lights: a wide key lights from any of its
 * cells [data] (Keyboard.md, Render: 41-43 to 40, 46-50 to 45, 52 to 51,
 * 54 to 53). */
export function litNode(row: number, col: number): number {
  let hi = row * COLS + col;
  if (hi >= 41 && hi <= 43) hi = 40;
  else if (hi >= 46 && hi <= 50) hi = 45;
  else if (hi === 52) hi = 51;
  else if (hi === 54) hi = 53;
  return NODE_CELLS.indexOf(hi);
}

// ---- the model (Keyboard.md "Moving the highlight", "Pressing a key", "Editing") ----

/** The Keyboard node's state: the highlighted cell, the page (`mode`), shift
 * and caps, and the edit string with its cursor (-1: the whole string
 * selected, so the next edit replaces it). `max` is the string's limit:
 * 31, or a field's shorter one. */
export interface KeyboardState {
  row: number;
  col: number;
  mode: 0 | 1 | 2;
  shift: boolean;
  caps: boolean;
  text: string;
  cursor: number;
  max: number;
}

/** ShowKeyboard's load (x_default.xap:2749-2755): selectKey(0, 0), the
 * DONE key; `string` set, up to the limit, wholly selected (cursor -1);
 * shift, caps and the page cleared. */
export function openKeyboard(text = "", max: number = EDIT_MAX): KeyboardState {
  const m = Math.max(1, Math.min(EDIT_MAX, max));
  return { row: 0, col: 0, mode: 0, shift: false, caps: false, text: [...text].slice(0, m).join(""), cursor: -1, max: m };
}

const cellAt = (s: KeyboardState, row = s.row, col = s.col): Cell => PAGES[s.mode]![row * COLS + col]!;

/** selectUp and selectDown: round the rows, the column kept (the western
 * grids have no blank cells to skip). */
export function selectUp(s: KeyboardState): KeyboardState {
  return { ...s, row: s.row ? s.row - 1 : ROWS - 1 };
}
export function selectDown(s: KeyboardState): KeyboardState {
  return { ...s, row: s.row === ROWS - 1 ? 0 : s.row + 1 };
}

/** selectLeft [data] (Keyboard.md, 0x0005ae60, the western branch): column
 * 0 wraps to 10; on row 3 BACKSPACE (columns 7-10) steps to z (6); on row 4
 * `>` (9-10) steps to `<`'s last cell (8), `<` (7-8) to SPACE's last (6) and
 * SPACE (1-6) to SYMBOLS (0). */
export function selectLeft(s: KeyboardState): KeyboardState {
  let col = s.col;
  if (col === 0) col = COLS - 1;
  else if (s.row === 3) col = col > 6 ? 6 : col - 1;
  else if (s.row === 4) col = col > 8 ? 8 : col < 7 ? 0 : 6;
  else col--;
  return { ...s, col };
}

/** selectRight [data] (Keyboard.md, 0x0005af50): column 10 wraps to 0; on row
 * 3 z (6) steps onto BACKSPACE (7) and BACKSPACE wraps to 0; on row 4 the
 * page key steps to SPACE (1), SPACE to `<` (7), `<` to `>` (9) and `>`
 * wraps to 0. */
export function selectRight(s: KeyboardState): KeyboardState {
  let col = s.col;
  if (col === COLS - 1) col = 0;
  else if (s.row === 3) col = col < 7 ? col + 1 : 0;
  else if (s.row === 4) col = col >= 9 ? 0 : col === 0 ? 1 : col > 6 ? 9 : 7;
  else col++;
  return { ...s, col };
}

/** What an edit did: the state after it, whether it raised OnError (the
 * error sound), and DONE's trimmed string. */
export interface Edit { state: KeyboardState; error: boolean; done?: string }

const ok = (state: KeyboardState): Edit => ({ state, error: false });
const refused = (state: KeyboardState): Edit => ({ state, error: true });
/** Every edit first takes a selected string as an empty one, the cursor at 0. */
const unselect = (s: KeyboardState): KeyboardState => (s.cursor === -1 ? { ...s, text: "", cursor: 0 } : s);
const put = (s: KeyboardState, add: string): KeyboardState => {
  const t = [...s.text];
  t.splice(s.cursor, 0, ...add);
  return { ...s, text: t.join(""), cursor: s.cursor + [...add].length };
};
const lengthOf = (s: string) => [...s].length;

/** Backspace (0x0005b630): erases left of the cursor; at 0 it raises OnError
 * (a selected string is emptied first, then refused). */
export function backspace(s0: KeyboardState): Edit {
  const s = unselect(s0);
  if (s.cursor <= 0) return refused(s);
  const t = [...s.text];
  t.splice(s.cursor - 1, 1);
  return ok({ ...s, text: t.join(""), cursor: s.cursor - 1 });
}

/** CursorLeft and CursorRight (0x0005b700, 0x0005b740): from a selection to
 * 0 and to the end; otherwise one step, OnError at either end. */
export function cursorLeft(s: KeyboardState): Edit {
  if (s.cursor === -1) return ok({ ...s, cursor: 0 });
  return s.cursor > 0 ? ok({ ...s, cursor: s.cursor - 1 }) : refused(s);
}
export function cursorRight(s: KeyboardState): Edit {
  const n = lengthOf(s.text);
  if (s.cursor === -1) return ok({ ...s, cursor: n });
  return s.cursor < n ? ok({ ...s, cursor: s.cursor + 1 }) : refused(s);
}

/** Shift (0x0005b780): toggles shift on the alphabet and accents pages,
 * OnError on symbols. */
export function shift(s: KeyboardState): Edit {
  return s.mode === 1 ? refused(s) : ok({ ...s, shift: !s.shift });
}

/** CycleMode (0x0005b7b0): the next page, round the three. */
export function cycleMode(s: KeyboardState): KeyboardState {
  return { ...s, mode: ((s.mode + 1) % 3) as 0 | 1 | 2 };
}

/** Insert (0x0005b7e0): the string at the cursor, OnError if it would pass
 * the limit; clears shift. */
export function insert(s0: KeyboardState, add: string): Edit {
  const s = unselect(s0);
  if (lengthOf(s.text) + lengthOf(add) > s.max) return refused(s);
  return ok({ ...put(s, add), shift: false });
}

/** DONE (activate, code 9): the string with its spaces trimmed at both ends;
 * an empty or all-space string raises OnError and the keyboard stays. */
export function done(s: KeyboardState): Edit {
  const t = s.text.trim();
  if (!t) return refused(s);
  return { state: s, error: false, done: t };
}

/** activate (0x0005b340): press the highlighted key. */
export function activate(s: KeyboardState): Edit {
  const key = cellAt(s);
  switch (key) {
    case KC.shift: return shift(s);
    case KC.caps: return s.mode === 1 ? refused(s) : ok({ ...s, caps: !s.caps });
    case KC.alphabet: case KC.symbols: case KC.accents: return ok({ ...s, mode: (key - KC.alphabet) as 0 | 1 | 2 });
    case KC.left: return cursorLeft(s);
    case KC.right: return cursorRight(s);
    case KC.backspace: return backspace(s);
    case KC.done: return done(s);
    case KC.space: {
      // A full string takes no space and raises nothing.
      const u = unselect(s);
      return lengthOf(u.text) >= u.max ? ok(u) : ok(put(u, " "));
    }
    default: {
      const u = unselect(s);
      if (lengthOf(u.text) >= u.max) return refused(u);
      return ok({ ...put(u, u.caps !== u.shift ? upperKey(key as string) : (key as string)), shift: false });
    }
  }
}

// ---- the pad map (keyboard.xip default.xap:25-113; open-questions Q11) ----

/** The inputs the keyboard takes: the d-pad, A, B, and X (the next page);
 * LB and RB backspace and space, L3 shift, LT and RT the caret, Start DONE. */
export type KeyboardInput = "up" | "down" | "left" | "right" | "select" | "back" | "page" | "backspace" | "space" | "shift" | "caretLeft" | "caretRight" | "done";

/** The sounds: Global Keyboard Stroke 1 on a move, Stroke 2 on a press, and
 * Global Error Message B on any refusal (OnError). */
export type KeyboardCue = "stroke1" | "stroke2" | "error";

/** A standard-mapping pad's buttons [data] for the retail ones (A 0, B 1, X
 * 2, the d-pad 12-15; theKeyboardJoystick's OnLeftDown and OnRightDown are
 * the triggers, 6 and 7, OnLeftThumbDown is L3, 10). LB, RB and Start stand
 * in for White, Black and nothing (open-questions Q11: by eye). */
export const KEYBOARD_PAD: readonly (readonly [number, KeyboardInput])[] = [
  [0, "select"], [1, "back"], [2, "page"], [4, "backspace"], [5, "space"], [6, "caretLeft"], [7, "caretRight"],
  [9, "done"], [10, "shift"], [12, "up"], [13, "down"], [14, "left"], [15, "right"],
];

/** The inputs a pad is holding down. */
export function keyboardPadHeld(pad: { buttons: ReadonlyArray<{ pressed: boolean }> }): KeyboardInput[] {
  return KEYBOARD_PAD.filter(([i]) => pad.buttons[i]?.pressed).map(([, a]) => a);
}

/** What one input does: the state after, the sounds, and DONE's string or
 * a cancel. A press plays Stroke 2 after the key acts (its OnError's error
 * sound first); a move Stroke 1; B, X, the triggers and L3 nothing of their
 * own [data] (kb/:25-113). Start is DONE and sounds as A on DONE does (by eye). */
export function keyboardStep(s: KeyboardState, input: KeyboardInput): { state: KeyboardState; cues: KeyboardCue[]; outcome: { kind: "done"; text: string } | { kind: "cancel" } | null } {
  const of = (e: Edit, press: boolean) => {
    const cues: KeyboardCue[] = e.error ? ["error"] : [];
    if (press) cues.push("stroke2");
    return { state: e.state, cues, outcome: e.done !== undefined ? { kind: "done" as const, text: e.done } : null };
  };
  switch (input) {
    case "up": return { state: selectUp(s), cues: ["stroke1"], outcome: null };
    case "down": return { state: selectDown(s), cues: ["stroke1"], outcome: null };
    case "left": return { state: selectLeft(s), cues: ["stroke1"], outcome: null };
    case "right": return { state: selectRight(s), cues: ["stroke1"], outcome: null };
    case "select": return of(activate(s), true);
    case "back": return { state: s, cues: [], outcome: { kind: "cancel" } };
    case "page": return { state: cycleMode(s), cues: [], outcome: null };
    case "backspace": return of(backspace(s), true);
    case "space": return of(insert(s, " "), true);
    case "shift": return of(shift(s), false);
    case "caretLeft": return of(cursorLeft(s), false);
    case "caretRight": return of(cursorRight(s), false);
    case "done": return of(done(s), true);
  }
}

// ---- the scene ----

/** The keyboard layer's viewpoint [data] (x_default.xap:2639-2643): no
 * orientation, so it looks down -z. */
export const KEYBOARD_VIEWPOINT: Viewpoint = { position: [10, 6, 150], orientation: [0, 1, 0, 0], fov: 1.2 };

/** theKeyboardTransform's grow [data] (x_default.xap:2648-2651, 2795-2796,
 * 2716-2717): scale 0 and alpha 0 at rest, to 1 over its fade on show and
 * back on close. */
export const GROW = { fade: 0.25 } as const;

/** The root theEnglishKeyboard's scale [data] (kb/:10). */
const ROOT_SCALE = 100;

/** The key colours [data] (materials.cpp CKeyMatInfo::Setup:942-978 on the
 * retail Keyboard section, materials_retail.inl:175-181): a Key's side is
 * ColorB less 33 alpha and its front ColorC less (5, 33, 0, 19); a
 * BrightKey's ColorB and ColorC as they are; the highlighted key ColorA,
 * its front 65 less alpha. */
export const KEY_COLOURS = {
  Key: { side: [243, 255, 107, 222], front: [20, 192, 0, 15] },
  BrightKey: { side: [243, 255, 107, 255], front: [25, 225, 0, 34] },
  lit: { side: [178, 208, 0, 255], front: [178, 208, 0, 190] },
} as const satisfies Record<string, Falloff>;

/** A word's colours [data] (KeyTextStage): ColorD at 178, which is NavType's
 * numbers, and black at 192 when highlighted, which is Material #133's. */
const LABEL = { rest: "NavType", lit: "Material #133" } as const;

/** The title's Text: Heading, justify middle, inner turn and scale 0.1
 * [data] (kb/:357-388). */
const TITLE: { t: V3; r: V4; s: number; so: V4 } = { t: [0.1745, 0.5184, 0.2742], r: [-1, -0.001872, 0.002462, -1.571], s: 0.7869, so: [0.4145, -0.5312, -0.7389, -0.2257] };
/** The edit line: Body, NavType, width -16.8 (no wrap) [data] (kb/:393-415). */
const EDIT_LINE: { t: V3; r: V4; s: number; so: V4 } = { t: [-0.45, 0.4, 0.2742], r: TITLE.r, s: 0.07869, so: TITLE.so };
const FACE_UP: V4 = [1, 0, 0, -1.571];
/** A key's word: turned to face out, scale 5.25 [data] (kb/ key Transforms). */
const LABEL_SCALE = 5.25;
/** The cursor quad in the line's units: x to x + 0.1, y -0.1 to 0.75, the
 * line's colour at full alpha [data] (Theseus Text.md, CreateCursorMesh). */
const CARET = { w: 0.1, y0: -0.1, y1: 0.75 } as const;
/** The edit line's box in its own units: its width 16.8 [data] (kb/:393-415,
 * -16.8: no wrap) across, and the cursor's height with a little below for
 * descenders (by eye: the box is only the tap target over the line). */
export const LINE_BOX = { x0: 0, x1: 16.8, y0: -0.3, y1: 1 } as const;

/** The caret nearest `x` along a line of `text`, `x` in the line's units and
 * `width` a string's width in them: the code point boundary closest to it. */
export function caretFor(text: string, x: number, width: (s: string) => number): number {
  const cps = [...text];
  let best = 0, bestD = Math.abs(x);
  for (let i = 1; i <= cps.length; i++) {
    const d = Math.abs(width(cps.slice(0, i).join("")) - x);
    if (d < bestD) { best = i; bestD = d; }
  }
  return best;
}

/** A part's geometry with every face turned out (from the solid's middle),
 * for the keys, which cull their backs (MK_KEY has no cull-none flag). */
function outward(src: THREE.BufferGeometry): THREE.BufferGeometry {
  const g = (src.index ? src.toNonIndexed() : src.clone());
  const p = g.attributes.position!;
  const mid = new THREE.Vector3();
  for (let i = 0; i < p.count; i++) mid.add(new THREE.Vector3().fromBufferAttribute(p, i));
  mid.divideScalar(p.count);
  const a = new THREE.Vector3(), b = new THREE.Vector3(), c = new THREE.Vector3(), n = new THREE.Vector3(), m = new THREE.Vector3();
  for (let i = 0; i < p.count; i += 3) {
    a.fromBufferAttribute(p, i); b.fromBufferAttribute(p, i + 1); c.fromBufferAttribute(p, i + 2);
    n.subVectors(b, a).cross(m.subVectors(c, a));
    m.copy(a).add(b).add(c).divideScalar(3).sub(mid);
    if (n.dot(m) < 0) {
      p.setXYZ(i + 1, c.x, c.y, c.z);
      p.setXYZ(i + 2, b.x, b.y, b.z);
    }
  }
  g.deleteAttribute("normal");
  g.computeVertexNormals();
  return g;
}

const SOLID_VERT = /* glsl */ `void main() { gl_Position = projectionMatrix * modelViewMatrix * vec4(position, 1.0); }`;
const SOLID_FRAG = /* glsl */ `
  uniform vec4 colour;
  void main() { gl_FragColor = colour; }
`;

/** The on-screen keyboard: its layer and the calls the script makes. */
export interface Keyboard {
  readonly layer: Layer;
  /** Shown (ShowKeyboard called, not closed since). */
  readonly shown: boolean;
  readonly title: string;
  readonly state: KeyboardState;
  /** ShowKeyboard: the title, the string to start from (wholly selected) and
   * its limit (31 unless a field's is shorter). */
  show(o: { title: string; text?: string; max?: number }, now: number): void;
  /** CloseKeyboard: shrinks away, the wash fades. Silent. */
  close(now: number): void;
  /** A pad or key input. DONE (accepted) and B close the keyboard. */
  act(input: KeyboardInput, now: number): { cues: KeyboardCue[]; outcome: { kind: "done"; text: string } | { kind: "cancel" } | null };
  /** The pointer on a cell: it takes the highlight, no sound (this
   * project's; retail has no pointer). */
  point(row: number, col: number): void;
  /** Mirror a page input into the line (slice 7): its value and caret, null
   * for the whole string selected. The highlight and page stay. */
  mirror(value: string, caret: number | null): void;
  /** The keys, where they land on a picture of `aspect` once grown, as boxes
   * from 0 to 1 (y down), each with its first cell. */
  targets(aspect: number, tall?: number): { row: number; col: number; box: Box }[];
  /** The edit line (`LINE_BOX`) where it lands on a picture of `aspect` once
   * grown, from 0 to 1 (y down); null while hidden. */
  lineBox(aspect: number, tall?: number): Box | null;
  /** The caret at `u` (0 to 1) across `lineBox`: a tap on the line. */
  caretAt(u: number): number;
  /** Called after every change of the state, the title or shown. */
  onChange: ((s: KeyboardState) => void) | null;
}

export function createKeyboard(): Keyboard {
  const files = createFilesMaterials(KEYBOARD_MASKS);
  const alpha: THREE.IUniform<number> = { value: 0 };
  let order = 0;
  const place = (mesh: THREE.Mesh, into: THREE.Object3D) => {
    mesh.renderOrder = order++;
    patch(mesh.material as THREE.Material, alpha);
    into.add(mesh);
  };
  const nodeOf = (n: { t?: V3; r?: V4; s?: number; so?: V4 }, name?: string) => {
    const o = new THREE.Object3D();
    o.matrixAutoUpdate = false;
    o.matrix.copy(nodeMatrix(n));
    if (name) o.name = name;
    return o;
  };

  // theKeyboardTransform (the grow), then theEnglishKeyboard at scale 100.
  const grow = new THREE.Object3D();
  grow.name = "theKeyboardTransform";
  grow.matrixAutoUpdate = false;
  const english = nodeOf({ s: ROOT_SCALE }, "theEnglishKeyboard");
  grow.add(english);

  // The frame: tubes, the panel back, panels 1-5, the title (Render's frame first).
  for (const n of KEYBOARD_FRAME) {
    const o = nodeOf(n, n.name);
    const geo = partGeometry(n.part);
    const mat = geo && files.get(n.mat, geo, n.part);
    if (!geo || !mat) throw new Error(`the keyboard has no ${n.part} in ${n.mat}`);
    place(new THREE.Mesh(geo, mat), o);
    english.add(o);
  }
  const titleNode = nodeOf(TITLE, "Sound_2_Text_title");
  const titleText = nodeOf({ r: FACE_UP, s: 0.1 });
  titleNode.add(titleText);
  english.add(titleNode);
  const titleOrder = order++;

  // The edit line, then the keys (Render's text, then each key node).
  const lineNode = nodeOf(EDIT_LINE, "text");
  const lineText = nodeOf({ r: FACE_UP });
  lineNode.add(lineText);
  english.add(lineNode);
  const line = dataText("", "NavType", "begin");
  line.scale.setScalar(BODY_CAP);
  place(line, lineText);
  const caretMat = new THREE.ShaderMaterial({ uniforms: { colour: { value: new THREE.Vector4(190 / 255, 250 / 255, 94 / 255, 1) } }, vertexShader: SOLID_VERT, fragmentShader: SOLID_FRAG, transparent: true, depthWrite: false, side: THREE.DoubleSide });
  const caret = new THREE.Mesh(new THREE.PlaneGeometry(CARET.w, CARET.y1 - CARET.y0).translate(CARET.w / 2, (CARET.y0 + CARET.y1) / 2, 0), caretMat);
  place(caret, lineText);

  const keyMats = {
    Key: falloff(KEY_COLOURS.Key),
    BrightKey: falloff(KEY_COLOURS.BrightKey),
    lit: falloff(KEY_COLOURS.lit),
  };
  for (const m of Object.values(keyMats)) patch(m, alpha);
  const solids = new Map<string, THREE.BufferGeometry>();
  const keys = KEYBOARD_KEYS.map((n: KeyboardNode) => {
    const o = nodeOf(n, n.name);
    let geo = solids.get(n.part);
    if (!geo) { geo = outward(partGeometry(n.part)!); solids.set(n.part, geo); }
    const rest = keyMats[n.mat as "Key" | "BrightKey"];
    const mesh = new THREE.Mesh(geo, rest);
    mesh.renderOrder = order++;
    o.add(mesh);
    const wordNode = nodeOf({ t: n.label, r: FACE_UP, s: LABEL_SCALE });
    const word = dataText("", LABEL.rest, "middle");
    word.scale.setScalar(BODY_CAP);
    place(word, wordNode);
    o.add(wordNode);
    english.add(o);
    return { mesh, rest, word, said: "", lit: false };
  });

  let title = "";
  let titleMesh: THREE.Mesh | null = null;
  const setTitle = (s: string) => {
    if (titleMesh) {
      titleText.remove(titleMesh);
      ((titleMesh.material as THREE.ShaderMaterial).uniforms.map?.value as THREE.Texture | null)?.dispose();
      (titleMesh.material as THREE.Material).dispose();
      titleMesh.geometry.dispose();
      titleMesh = null;
    }
    title = s;
    // The Heading face is capitals; the scene file's title is too.
    titleMesh = s ? textMesh("heading", s.toUpperCase(), "NavType", "middle") : null;
    if (titleMesh) {
      titleMesh.renderOrder = titleOrder;
      patch(titleMesh.material as THREE.Material, alpha);
      titleText.add(titleMesh);
    }
  };

  let state = openKeyboard();
  let shown = false;
  const draw = () => {
    const lit = litNode(state.row, state.col);
    keys.forEach((k, i) => {
      const said = cellLabel(PAGES[state.mode]![NODE_CELLS[i]!]!, state);
      if (said !== k.said) { k.word.setText(said); k.said = said; }
      const on = i === lit;
      if (on !== k.lit) {
        k.mesh.material = on ? keyMats.lit : k.rest;
        k.word.setColour(on ? LABEL.lit : LABEL.rest);
        k.lit = on;
      }
    });
    line.setText(state.text);
    // The node draws the cursor where it is; a selection (-1) draws none.
    caret.visible = state.cursor >= 0;
    caret.position.x = state.cursor >= 0 ? measureData([...state.text].slice(0, state.cursor).join("")) * BODY_CAP : 0;
  };

  // The grow: scale and alpha lerped straight from where they are when
  // written, over the fade (CTransform's SetScale and SetAlpha).
  const g = { s0: 0, s1: 0, start: -Infinity };
  const at = (now: number) => Math.min(1, Math.max(0, (now - g.start) / GROW.fade));
  const advance = (now: number) => {
    const k = at(now);
    const s = g.s0 + (g.s1 - g.s0) * k;
    grow.matrix.makeScale(s, s, s);
    alpha.value = s;
  };
  const write = (to: number, now: number) => {
    const k = at(now);
    g.s0 = g.s0 + (g.s1 - g.s0) * k;
    g.s1 = to;
    g.start = now;
  };
  advance(0);
  draw();

  const layer = createLayer({ name: "keyboard", fade: LAYER.fade, viewpoint: KEYBOARD_VIEWPOINT, content: grow, tick: (now) => { advance(now); files.advance(now); } });
  const changed = () => api.onChange?.(state);

  /** Runs `f` with the keyboard grown and the layer's camera set to `aspect`,
   * `box` projecting a local box under a world matrix to the picture. */
  const grown = <T>(aspect: number, tall: number, f: (box: (b: THREE.Box3, m: THREE.Matrix4) => Box) => T): T => {
    const cam = layer.camera;
    const fov = THREE.MathUtils.radToDeg(2 * Math.atan(Math.tan(KEYBOARD_VIEWPOINT.fov / 2) * tall));
    if (cam.aspect !== aspect || cam.fov !== fov) { cam.aspect = aspect; cam.fov = fov; cam.updateProjectionMatrix(); }
    // Where the keys land once grown, whatever the grow's moment.
    const was = grow.matrix.clone();
    grow.matrix.identity();
    layer.scene.updateMatrixWorld(true);
    cam.updateMatrixWorld();
    const w = new THREE.Box3(), p = new THREE.Vector3();
    const out = f((local, m) => {
      const b = { x0: 1, y0: 1, x1: 0, y1: 0 };
      w.copy(local).applyMatrix4(m);
      for (let c = 0; c < 8; c++) {
        p.set(c & 1 ? w.max.x : w.min.x, c & 2 ? w.max.y : w.min.y, c & 4 ? w.max.z : w.min.z).project(cam);
        const x = (p.x + 1) / 2, y = (1 - p.y) / 2;
        b.x0 = Math.min(b.x0, x); b.x1 = Math.max(b.x1, x);
        b.y0 = Math.min(b.y0, y); b.y1 = Math.max(b.y1, y);
      }
      return b;
    });
    grow.matrix.copy(was);
    layer.scene.updateMatrixWorld(true);
    return out;
  };

  const api: Keyboard = {
    layer,
    get shown() { return shown; },
    get title() { return title; },
    get state() { return state; },
    onChange: null,
    show(o, now) {
      state = openKeyboard(o.text ?? "", o.max);
      setTitle(o.title);
      draw();
      write(1, now);
      layer.show(now);
      shown = true;
      changed();
    },
    close(now) {
      if (!shown) return;
      write(0, now);
      layer.hide(now);
      shown = false;
      changed();
    },
    act(input, now) {
      if (!shown) return { cues: [], outcome: null };
      const r = keyboardStep(state, input);
      const moved = r.state !== state;
      state = r.state;
      draw();
      if (r.outcome) api.close(now);
      else if (moved) changed();
      return { cues: r.cues, outcome: r.outcome };
    },
    point(row, col) {
      if (!shown || row < 0 || row >= ROWS || col < 0 || col >= COLS) return;
      if (litNode(row, col) === litNode(state.row, state.col)) return;
      state = { ...state, row, col };
      draw();
      changed();
    },
    mirror(value, c) {
      const text = [...value].slice(0, state.max).join("");
      const cursor = c === null ? -1 : Math.max(0, Math.min(lengthOf(text), c));
      if (text === state.text && cursor === state.cursor) return;
      state = { ...state, text, cursor };
      draw();
    },
    targets(aspect, tall = 1) {
      if (!shown) return [];
      return grown(aspect, tall, (box) => keys.map((k, i) => {
        if (!k.mesh.geometry.boundingBox) k.mesh.geometry.computeBoundingBox();
        const cell = NODE_CELLS[i]!;
        return { row: Math.floor(cell / COLS), col: cell % COLS, box: box(k.mesh.geometry.boundingBox!, k.mesh.matrixWorld) };
      }));
    },
    lineBox(aspect, tall = 1) {
      if (!shown) return null;
      const local = new THREE.Box3(new THREE.Vector3(LINE_BOX.x0, LINE_BOX.y0, 0), new THREE.Vector3(LINE_BOX.x1, LINE_BOX.y1, 0));
      return grown(aspect, tall, (box) => box(local, lineText.matrixWorld));
    },
    caretAt(u) {
      return caretFor(state.text, Math.max(0, Math.min(1, u)) * (LINE_BOX.x1 - LINE_BOX.x0) + LINE_BOX.x0, (w) => measureData(w) * BODY_CAP);
    },
  };
  return api;
}
