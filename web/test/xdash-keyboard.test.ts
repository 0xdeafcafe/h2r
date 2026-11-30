import { describe, expect, test } from "bun:test";
import * as THREE from "three";
import {
  activate, backspace, cellLabel, COLS, createKeyboard, cursorLeft, cursorRight, done, insert, KC, KEYBOARD_PAD, keyboardPadHeld,
  keyboardStep, type KeyboardState, litNode, NODE_CELLS, openKeyboard, PAGES, ROWS, selectDown, selectLeft, selectRight, selectUp, upperKey,
} from "../src/xdash/keyboard";
import { KEYBOARD_KEYS, KEYBOARD_PARTS } from "../src/xdash/keyboardParts";
import { partGeometry } from "../src/xdash/parts";
import { createXdashScene } from "../src/xdash/scene";

// The replica's words are painted on canvases: a stand-in, as only the layout matters here.
const ctx: object = new Proxy({}, { get: (_t, k) => (k === "measureText" ? () => ({ width: 10, actualBoundingBoxAscent: 5, actualBoundingBoxDescent: 1 }) : () => ctx), set: () => true });
(globalThis as { document?: unknown }).document ??= { createElement: () => ({ width: 1, height: 1, getContext: () => ctx, style: {} }) };

const at = (row: number, col: number, o: Partial<KeyboardState> = {}): KeyboardState => ({ ...openKeyboard(), row, col, ...o });
const walk = (s: KeyboardState, f: (s: KeyboardState) => KeyboardState, n: number) => {
  const cols: number[] = [];
  for (let i = 0; i < n; i++) { s = f(s); cols.push(s.col); }
  return cols;
};

describe("the grid (Keyboard.md, keyboard_node.cpp)", () => {
  test("three pages of 5 x 11, 45 key nodes over 55 cells", () => {
    for (const p of PAGES) expect(p.length).toBe(ROWS * COLS);
    expect(NODE_CELLS.length).toBe(45);
    expect(KEYBOARD_KEYS.length).toBe(45);
    // Every page repeats its wide keys over the same cells, so one node map fits all.
    for (const p of PAGES) expect(p.flatMap((c, i) => (i > 0 && p[i - 1] === c ? [] : [i]))).toEqual([...NODE_CELLS]);
  });

  test("the alpha page reads as retail's", () => {
    const row = (r: number) => PAGES[0]!.slice(r * COLS, r * COLS + COLS).map((c) => cellLabel(c, { caps: false, shift: false }));
    expect(row(0)).toEqual(["DONE", ..."1234567890"]);
    expect(row(3)).toEqual(["ACCENTS", ..."uvwxyz", "BACKSPACE", "BACKSPACE", "BACKSPACE", "BACKSPACE"]);
    expect(row(4)).toEqual(["SYMBOLS", "SPACE", "SPACE", "SPACE", "SPACE", "SPACE", "SPACE", "<", "<", ">", ">"]);
  });

  test("the key nodes' meshes match their cells: wide keys on the wide meshes", () => {
    const part = (i: number) => KEYBOARD_KEYS[i]!.part;
    expect(part(litNode(0, 0))).toBe("kb_function");
    expect(part(litNode(3, 8))).toBe("kb_backspace");
    expect(part(litNode(4, 3))).toBe("kb_space");
    expect(part(litNode(4, 8))).toBe("kb_arrow");
    expect(part(litNode(4, 10))).toBe("kb_arrow");
    expect(part(litNode(1, 5))).toBe("kb_key");
  });

  test("a wide key lights from any of its cells", () => {
    expect(litNode(3, 7)).toBe(40);
    expect(litNode(3, 10)).toBe(40);
    expect(litNode(4, 1)).toBe(42);
    expect(litNode(4, 6)).toBe(42);
    expect(litNode(4, 7)).toBe(litNode(4, 8));
    expect(litNode(4, 9)).toBe(litNode(4, 10));
  });

  test("CharUpperW's capitals: sharp s and the symbols stay", () => {
    expect(upperKey("a")).toBe("A");
    expect(upperKey("é")).toBe("É");
    expect(upperKey("ÿ")).toBe("Ÿ");
    expect(upperKey("ß")).toBe("ß");
    expect(upperKey("€")).toBe("€");
    expect(cellLabel("q", { caps: true, shift: true })).toBe("q");
    expect(cellLabel("q", { caps: false, shift: true })).toBe("Q");
  });
});

describe("moving the highlight (Keyboard.md, selectUp/Down/Left/Right)", () => {
  test("up and down wrap round the rows and keep the column", () => {
    expect(selectUp(at(0, 9))).toMatchObject({ row: 4, col: 9 });
    expect(selectDown(at(4, 9))).toMatchObject({ row: 0, col: 9 });
    expect(selectUp(at(4, 3))).toMatchObject({ row: 3, col: 3 });
  });

  test("left and right wrap round a plain row", () => {
    expect(walk(at(1, 0), selectRight, 11)).toEqual([1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 0]);
    expect(walk(at(1, 0), selectLeft, 2)).toEqual([10, 9]);
  });

  test("row 3: BACKSPACE is one stop, landed on at its first cell", () => {
    expect(walk(at(3, 5), selectRight, 3)).toEqual([6, 7, 0]);
    expect(walk(at(3, 0), selectLeft, 3)).toEqual([10, 6, 5]);
    // Up from BACKSPACE's last cell keeps column 10.
    expect(selectUp(at(3, 10))).toMatchObject({ row: 2, col: 10 });
  });

  test("row 4: SYMBOLS, SPACE, < and > are four stops", () => {
    expect(walk(at(4, 0), selectRight, 4)).toEqual([1, 7, 9, 0]);
    expect(walk(at(4, 0), selectLeft, 4)).toEqual([10, 8, 6, 0]);
    // From inside a wide key, as a move up or down leaves it.
    expect(selectRight(at(4, 4)).col).toBe(7);
    expect(selectRight(at(4, 8)).col).toBe(9);
    expect(selectLeft(at(4, 4)).col).toBe(0);
    expect(selectLeft(at(4, 9)).col).toBe(8);
  });
});

describe("pressing and editing (Keyboard.md, activate and the editing functions)", () => {
  test("opens on DONE with the string wholly selected", () => {
    expect(openKeyboard("My Mix")).toEqual({ row: 0, col: 0, mode: 0, shift: false, caps: false, text: "My Mix", cursor: -1, max: 31 });
    expect(openKeyboard("x".repeat(40)).text.length).toBe(31);
    expect(openKeyboard("MasterChiefTheGreat", 15).text).toBe("MasterChiefTheG");
  });

  test("the first key typed replaces a selection; shift is one letter, caps stays", () => {
    let s = activate(at(1, 1, { text: "old" })).state; // a
    expect(s).toMatchObject({ text: "a", cursor: 1 });
    s = activate({ ...s, row: 1, col: 0 }).state; // SHIFT
    s = activate({ ...s, row: 1, col: 2 }).state; // B
    s = activate({ ...s, row: 1, col: 3 }).state; // c
    expect(s.text).toBe("aBc");
    s = activate({ ...s, row: 2, col: 0 }).state; // CAPS LOCK
    s = activate({ ...s, row: 1, col: 4 }).state;
    s = activate({ ...s, row: 1, col: 4 }).state;
    expect(s.text).toBe("aBcDD");
  });

  test("the limit refuses a character; SPACE at the limit is silent", () => {
    const full = { ...openKeyboard("", 3), text: "abc", cursor: 3 };
    expect(activate({ ...full, row: 1, col: 1 })).toMatchObject({ error: true, state: { text: "abc" } });
    expect(activate({ ...full, row: 4, col: 3 })).toMatchObject({ error: false, state: { text: "abc" } });
    expect(insert(full, " ").error).toBe(true);
  });

  test("the cursor: from a selection to the ends, then a step, refused at the ends", () => {
    const s = at(0, 0, { text: "abc" });
    expect(cursorLeft(s).state.cursor).toBe(0);
    expect(cursorRight(s).state.cursor).toBe(3);
    expect(cursorRight({ ...s, cursor: 3 }).error).toBe(true);
    expect(cursorLeft({ ...s, cursor: 0 }).error).toBe(true);
    expect(insert({ ...s, cursor: 1 }, "X").state).toMatchObject({ text: "aXbc", cursor: 2 });
  });

  test("backspace erases left of the cursor; on a selection it empties it and refuses", () => {
    expect(backspace(at(0, 0, { text: "abc", cursor: 2 })).state).toMatchObject({ text: "ac", cursor: 1 });
    expect(backspace(at(0, 0, { text: "abc" }))).toMatchObject({ error: true, state: { text: "", cursor: 0 } });
  });

  test("DONE trims spaces; an empty string is refused", () => {
    expect(done(at(0, 0, { text: "  Master Chief  " }))).toMatchObject({ error: false, done: "Master Chief" });
    expect(done(at(0, 0, { text: "   " })).error).toBe(true);
  });

  test("the page keys and shift on symbols", () => {
    let s = activate(at(4, 0)).state; // SYMBOLS
    expect(s.mode).toBe(1);
    expect(cellLabel(PAGES[1]![4 * COLS]!, s)).toBe("ALPHABET");
    expect(activate({ ...s, row: 1, col: 0 }).error).toBe(true); // SHIFT refused on symbols
    expect(activate({ ...s, row: 2, col: 0 }).error).toBe(true); // CAPS LOCK too
    s = activate({ ...s, row: 3, col: 0 }).state; // ACCENTS
    expect(s.mode).toBe(2);
    expect(cellLabel(PAGES[2]![3 * COLS]!, s)).toBe("ALPHABET");
    expect(PAGES[2]![3 * COLS]).toBe(KC.alphabet);
  });
});

describe("the pad map (kb/:25-113, open-questions Q11)", () => {
  const pad = (...pressed: number[]) => ({ buttons: Array.from({ length: 17 }, (_, i) => ({ pressed: pressed.includes(i) })) });

  test("the standard mapping's buttons", () => {
    expect(keyboardPadHeld(pad(4))).toEqual(["backspace"]);
    expect(keyboardPadHeld(pad(5))).toEqual(["space"]);
    expect(keyboardPadHeld(pad(10))).toEqual(["shift"]);
    expect(keyboardPadHeld(pad(6, 7))).toEqual(["caretLeft", "caretRight"]);
    expect(keyboardPadHeld(pad(9))).toEqual(["done"]);
    expect(keyboardPadHeld(pad(2))).toEqual(["page"]);
    expect(keyboardPadHeld(pad(0, 1))).toEqual(["select", "back"]);
    expect(new Set(KEYBOARD_PAD.map(([i]) => i)).size).toBe(KEYBOARD_PAD.length);
  });

  test("moves click Stroke 1; presses, LB and RB Stroke 2; X, the triggers and L3 are silent", () => {
    const s = at(1, 1, { text: "ab", cursor: 2 });
    expect(keyboardStep(s, "right").cues).toEqual(["stroke1"]);
    expect(keyboardStep(s, "select")).toMatchObject({ cues: ["stroke2"], state: { text: "aba" } });
    expect(keyboardStep(s, "backspace")).toMatchObject({ cues: ["stroke2"], state: { text: "a" } });
    expect(keyboardStep(s, "space")).toMatchObject({ cues: ["stroke2"], state: { text: "ab " } });
    expect(keyboardStep(s, "page")).toMatchObject({ cues: [], state: { mode: 1 } });
    expect(keyboardStep(s, "caretLeft")).toMatchObject({ cues: [], state: { cursor: 1 } });
    expect(keyboardStep(s, "shift")).toMatchObject({ cues: [], state: { shift: true } });
    expect(keyboardStep(s, "back")).toEqual({ state: s, cues: [], outcome: { kind: "cancel" } });
  });

  test("a refusal sounds the error before the stroke", () => {
    const s = at(1, 1, { text: "ab", cursor: 2 });
    expect(keyboardStep(s, "caretRight").cues).toEqual(["error"]);
    expect(keyboardStep({ ...s, mode: 1 }, "shift").cues).toEqual(["error"]);
    expect(keyboardStep({ ...s, text: "", cursor: 0 }, "backspace").cues).toEqual(["error", "stroke2"]);
  });

  test("Start is DONE: the trimmed string, or the error on an empty one", () => {
    expect(keyboardStep(at(2, 2, { text: " Chief " }), "done")).toMatchObject({ cues: ["stroke2"], outcome: { kind: "done", text: "Chief" } });
    expect(keyboardStep(at(2, 2, { text: "" }), "done")).toMatchObject({ cues: ["error", "stroke2"], outcome: null });
    expect(keyboardStep(at(0, 0, { text: "Chief" }), "select").outcome).toEqual({ kind: "done", text: "Chief" });
  });
});

describe("the keyboard overlay", () => {
  test("every part builds", () => {
    for (const k of Object.keys(KEYBOARD_PARTS)) expect(partGeometry(k)).not.toBeNull();
  });

  test("shows on DONE, grows in over the fade, and DONE closes it", () => {
    const kb = createKeyboard();
    const seen: string[] = [];
    kb.onChange = (s) => seen.push(s.text);
    kb.show({ title: "Enter gamertag", text: "Chief" }, 10);
    expect(kb.shown).toBe(true);
    expect(kb.title).toBe("Enter gamertag");
    expect(kb.state).toMatchObject({ row: 0, col: 0, cursor: -1, text: "Chief" });
    kb.layer.advance(10.125);
    expect(kb.layer.alpha).toBeCloseTo(0.375, 5);
    const grow = kb.layer.scene.getObjectByName("theKeyboardTransform")!;
    expect(grow.matrix.elements[0]).toBeCloseTo(0.5, 5);
    kb.layer.advance(11);
    expect(grow.matrix.elements[0]).toBe(1);
    expect(kb.act("select", 11)).toEqual({ cues: ["stroke2"], outcome: { kind: "done", text: "Chief" } });
    expect(kb.shown).toBe(false);
    expect(kb.act("select", 11)).toEqual({ cues: [], outcome: null });
    expect(seen).toEqual(["Chief", "Chief"]);
  });

  test("the hidden input mirrors in; the keys report their edits", () => {
    const kb = createKeyboard();
    kb.show({ title: "T", text: "abc", max: 15 }, 0);
    kb.mirror("abcd", 2);
    expect(kb.state).toMatchObject({ text: "abcd", cursor: 2 });
    kb.mirror("x".repeat(20), null);
    expect(kb.state).toMatchObject({ text: "x".repeat(15), cursor: -1 });
    let last = "";
    kb.onChange = (s) => { last = s.text; };
    kb.act("backspace", 1);
    expect(last).toBe("");
  });

  test("the keys land on the picture in their grid's order", () => {
    const kb = createKeyboard();
    kb.show({ title: "T" }, 0);
    const t = kb.targets(4 / 3);
    expect(t.length).toBe(45);
    const mid = (r: number, c: number) => { const b = t.find((k) => k.row === r && k.col === c)!.box; return [(b.x0 + b.x1) / 2, (b.y0 + b.y1) / 2] as const; };
    // Left to right, top to bottom, all on the picture.
    expect(mid(1, 1)[0]).toBeLessThan(mid(1, 2)[0]);
    expect(mid(0, 1)[1]).toBeLessThan(mid(1, 1)[1]);
    for (const k of t) for (const v of [k.box.x0, k.box.x1, k.box.y0, k.box.y1]) { expect(v).toBeGreaterThan(0); expect(v).toBeLessThan(1); }
    kb.point(2, 3);
    expect(kb.state).toMatchObject({ row: 2, col: 3 });
  });

  test("the keys' faces turn out (they cull their backs)", () => {
    const kb = createKeyboard();
    const key = kb.layer.scene.getObjectByName("Sound_2_key_1")!.children[0] as THREE.Mesh;
    const p = key.geometry.attributes.position!, n = key.geometry.attributes.normal!;
    const mid = new THREE.Vector3();
    for (let i = 0; i < p.count; i++) mid.add(new THREE.Vector3().fromBufferAttribute(p, i));
    mid.divideScalar(p.count);
    for (let i = 0; i < p.count; i += 3) {
      const c = new THREE.Vector3().fromBufferAttribute(p, i).add(new THREE.Vector3().fromBufferAttribute(p, i + 1)).add(new THREE.Vector3().fromBufferAttribute(p, i + 2)).divideScalar(3);
      expect(new THREE.Vector3().fromBufferAttribute(n, i).dot(c.sub(mid))).toBeGreaterThanOrEqual(0);
    }
  });

  test("the scene's layers: the keyboard under the message, and it owns the input", () => {
    const x = createXdashScene();
    expect(x.layers.all.map((l) => l.name)).toEqual(["keyboard", "message", "wait"]);
    x.keyboard.show({ title: "T" }, 0);
    expect(x.layers.owner).toBe(x.keyboard.layer);
    x.message.tell("That gamertag won't work.", 0);
    expect(x.layers.owner).toBe(x.message.layer);
  });
});
