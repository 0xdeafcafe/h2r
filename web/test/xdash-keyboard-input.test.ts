import { describe, expect, test } from "bun:test";
import { caretFor, createKeyboard, insert, keyboardStep, LINE_BOX, openKeyboard } from "../src/xdash/keyboard";
import { codePointsOf, isFill, KEYBOARD_FIELDS, mirrorOf, overLimit, selectionFor, typedCues, unitsOf } from "../src/dash/keyboardInput";

// The replica's words are painted on canvases: a stand-in, as only the layout matters here.
const ctx: object = new Proxy({}, { get: (_t, k) => (k === "measureText" ? () => ({ width: 10, actualBoundingBoxAscent: 5, actualBoundingBoxDescent: 1 }) : () => ctx), set: () => true });
(globalThis as { document?: unknown }).document ??= { createElement: () => ({ width: 1, height: 1, getContext: () => ctx, style: {} }) };

describe("the hidden input's mirroring", () => {
  test("UTF-16 and code point indices convert both ways, a pair as one", () => {
    const s = "a😀b";
    expect(unitsOf(s, 0)).toBe(0);
    expect(unitsOf(s, 2)).toBe(3);
    expect(unitsOf(s, 9)).toBe(4);
    expect(codePointsOf(s, 3)).toBe(2);
    expect(codePointsOf(s, 2)).toBe(2);
    expect(codePointsOf(s, 4)).toBe(3);
  });

  test("a collapsed caret mirrors as its code point", () => {
    expect(mirrorOf("abc", 1, 1)).toEqual({ value: "abc", caret: 1 });
    expect(mirrorOf("😀x", 2, 2)).toEqual({ value: "😀x", caret: 1 });
  });

  test("the whole value selected is retail's cursor -1; part of it is the focus end", () => {
    expect(mirrorOf("My Mix", 0, 6)).toEqual({ value: "My Mix", caret: null });
    expect(mirrorOf("My Mix", 1, 3)).toEqual({ value: "My Mix", caret: 3 });
    expect(mirrorOf("My Mix", 1, 3, true)).toEqual({ value: "My Mix", caret: 1 });
    // An empty value has nothing to select: the caret at 0.
    expect(mirrorOf("", 0, 0)).toEqual({ value: "", caret: 0 });
  });

  test("the model's cursor goes back out as a selection in UTF-16", () => {
    expect(selectionFor("My Mix", -1)).toEqual([0, 6]);
    expect(selectionFor("a😀b", 2)).toEqual([3, 3]);
    expect(selectionFor("", 0)).toEqual([0, 0]);
  });

  test("model and input round-trip: mirror out, then back, is the same state", () => {
    for (const [text, cursor] of [["My Mix", -1], ["My Mix", 0], ["My Mix", 3], ["a😀b", 2], ["", 0]] as const) {
      const [a, b] = selectionFor(text, cursor);
      const m = mirrorOf(text, a, b);
      expect(m.caret ?? -1).toBe(text === "" ? 0 : cursor);
    }
  });

  test("an autofill is a replacement or an input with no type", () => {
    expect(isFill("insertReplacementText")).toBe(true);
    expect(isFill(undefined)).toBe(true);
    expect(isFill("")).toBe(true);
    expect(isFill("insertText")).toBe(false);
    expect(isFill("insertFromPaste")).toBe(false);
  });

  test("typing plays Stroke 2, a refusal the error sound, a fill and undo nothing", () => {
    expect(typedCues("insertText", false)).toEqual(["stroke2"]);
    expect(typedCues("insertFromPaste", false)).toEqual(["stroke2"]);
    expect(typedCues("insertCompositionText", false)).toEqual(["stroke2"]);
    expect(typedCues("deleteContentBackward", false)).toEqual(["stroke2"]);
    expect(typedCues("insertText", true)).toEqual(["error"]);
    expect(typedCues("insertReplacementText", false)).toEqual([]);
    expect(typedCues("historyUndo", false)).toEqual([]);
  });

  test("the limit counts code points, the selection replaced", () => {
    expect(overLimit("abcd", 4, 4, "e", 5)).toBe(false);
    expect(overLimit("abcde", 5, 5, "f", 5)).toBe(true);
    expect(overLimit("abcde", 0, 5, "xyz", 5)).toBe(false);
    expect(overLimit("ab😀", 4, 4, "cd", 5)).toBe(false);
    expect(overLimit("ab😀", 4, 4, "cde", 5)).toBe(true);
  });

  test("the account fields carry the autocomplete a password manager reads", () => {
    expect(KEYBOARD_FIELDS.username).toMatchObject({ name: "username", autocomplete: "username", maxLength: 15 });
    expect(KEYBOARD_FIELDS.code).toMatchObject({ name: "code", autocomplete: "one-time-code", inputMode: "numeric", maxLength: 9 });
  });
});

describe("the keyboard's side of the mirror", () => {
  test("caretFor finds the nearest code point boundary", () => {
    const w = (s: string) => [...s].length; // one unit a character
    expect(caretFor("abc", -1, w)).toBe(0);
    expect(caretFor("abc", 1.4, w)).toBe(1);
    expect(caretFor("abc", 1.6, w)).toBe(2);
    expect(caretFor("abc", 40, w)).toBe(3);
    expect(caretFor("😀😀", 1, w)).toBe(1);
  });

  test("a mirrored caret is where the next key inserts", () => {
    const k = createKeyboard();
    k.show({ title: "T", text: "abc" }, 0);
    k.mirror("abc", 1);
    expect(k.state.cursor).toBe(1);
    // A pad's SPACE (RB) writes at the mirrored caret.
    expect(keyboardStep(k.state, "space").state.text).toBe("a bc");
    k.mirror("abc", null);
    expect(k.state.cursor).toBe(-1);
    expect(insert(k.state, "x").state.text).toBe("x");
  });

  test("a mirror past the field's limit is cut to it, and reports no change", () => {
    const k = createKeyboard();
    k.show({ title: "T", text: "", max: 3 }, 0);
    let seen = 0;
    k.onChange = () => { seen++; };
    k.mirror("abcdef", 6);
    expect(k.state.text).toBe("abc");
    expect(k.state.cursor).toBe(3);
    expect(seen).toBe(0);
    expect(openKeyboard("abcdef", 3).text).toBe("abc");
  });

  test("the edit line's box sits on the picture above the keys, null while hidden", () => {
    const k = createKeyboard();
    expect(k.lineBox(1.5)).toBeNull();
    k.show({ title: "T", text: "" }, 0);
    const line = k.lineBox(1.5)!;
    expect(line.x0).toBeGreaterThan(0);
    expect(line.x1).toBeLessThan(1);
    expect(line.x1).toBeGreaterThan(line.x0);
    expect(line.y1).toBeGreaterThan(line.y0);
    const keys = k.targets(1.5);
    const top = Math.min(...keys.map((t) => t.box.y0));
    expect(line.y1).toBeLessThanOrEqual(top + 0.01);
    // A tap at the line's start is caret 0 (the stand-in canvas measures
    // every string alike, so caretFor's own test covers the rest).
    k.mirror("abc", 0);
    expect(k.caretAt(0)).toBe(0);
    expect(LINE_BOX.x1 - LINE_BOX.x0).toBeCloseTo(16.8);
  });
});
