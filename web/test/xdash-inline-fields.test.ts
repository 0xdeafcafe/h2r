// The field list typed in place and the keyboard's keys wherever the focus
// is (docs/live/web/xdash/accounts.md, "Typing in place"; overlays.md, "The
// hidden input").
import { describe, expect, test } from "bun:test";
import { CONTINUE_ROW, continueStep, EMPTY_VALUES, FIELD_INPUTS, fieldEnter, fieldTyped, filled } from "../src/dash/accountFlow";
import { KEYBOARD_FIELDS, strayKey } from "../src/dash/keyboardInput";

describe("keys while the keyboard shows and the focus is elsewhere", () => {
  test("Escape is B and Enter is DONE, with nothing clicked first", () => {
    expect(strayKey({ key: "Escape" })).toBe("back");
    expect(strayKey({ key: "Enter" })).toBe("done");
  });

  test("a key that types or edits goes to the input", () => {
    for (const key of ["a", "Z", "7", " ", "é", "😀", "Backspace", "Delete", "ArrowLeft", "ArrowRight", "Home", "End"]) expect(strayKey({ key })).toBe("type");
  });

  test("the browser's shortcuts and other keys are left alone", () => {
    expect(strayKey({ key: "v", metaKey: true })).toBeNull();
    expect(strayKey({ key: "r", ctrlKey: true })).toBeNull();
    expect(strayKey({ key: "Enter", altKey: true })).toBeNull();
    for (const key of ["Tab", "Shift", "F5", "ArrowUp", "PageDown"]) expect(strayKey({ key })).toBeNull();
  });
});

describe("the field list typed in place", () => {
  test("its inputs are the keyboard's: a username and a one-time code, so a password manager fills both", () => {
    expect(FIELD_INPUTS).toEqual([KEYBOARD_FIELDS.username, KEYBOARD_FIELDS.code]);
    expect(FIELD_INPUTS.map((f) => f.autocomplete)).toEqual(["username", "one-time-code"]);
  });

  test("typing holds the text as typed; no change and no field are nothing", () => {
    const v = fieldTyped(0, " Chief ", EMPTY_VALUES);
    expect(v).toEqual({ gamertag: " Chief ", code: "" });
    expect(fieldTyped(1, "123 456", v!)).toEqual({ gamertag: " Chief ", code: "123 456" });
    expect(fieldTyped(0, " Chief ", v!)).toBeNull();
    expect(fieldTyped(CONTINUE_ROW, "x", v!)).toBeNull();
    // CONTINUE's checks trim and normalize what was typed.
    expect(continueStep({ gamertag: " Chief ", code: "123 456" })).toEqual({ kind: "submit", gamertag: "Chief", code: "123456" });
  });

  test("Enter checks the field, then moves on: GAMERTAG to SIGN-IN CODE to CONTINUE", () => {
    expect(fieldEnter("gamertag", { gamertag: " Chief ", code: "" })).toEqual({ kind: "fields", values: { gamertag: "Chief", code: "" }, row: 1 });
    expect(fieldEnter("code", { gamertag: "Chief", code: "123 456" })).toEqual({ kind: "fields", values: { gamertag: "Chief", code: "123456" }, row: CONTINUE_ROW });
  });

  test("Enter on a refused value tells and returns to the same field", () => {
    const s = fieldEnter("code", { gamertag: "Chief", code: "12" });
    expect(s).toEqual({ kind: "tell", text: "The code is 6 digits.", then: { kind: "fields", row: 1 } });
    expect(fieldEnter("gamertag", { gamertag: "!!", code: "" }).kind).toBe("tell");
  });

  test("Enter on an empty field moves on; CONTINUE asks for it", () => {
    expect(fieldEnter("gamertag", { gamertag: "  ", code: "" })).toEqual({ kind: "fields", values: { gamertag: "", code: "" }, row: 1 });
  });

  test("a password manager filling both fields lands on CONTINUE", () => {
    const a = filled("username", "Chief", EMPTY_VALUES, 0)!;
    expect(a.row).toBe(0);
    const b = filled("code", "123456", a.values, a.row)!;
    expect(b).toEqual({ values: { gamertag: "Chief", code: "123456" }, row: CONTINUE_ROW });
  });
});
