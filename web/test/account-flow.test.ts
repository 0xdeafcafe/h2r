import { describe, expect, test } from "bun:test";
import {
  arriveRow, CONTINUE_ROW, continueStep, EMPTY_VALUES, FIELD_KEYBOARD, filled, keyboardDone, recoverFailed, selectRow, shownValues,
} from "../src/dash/accountFlow";
import { RecoverError, recoverMessage } from "../src/state/recovery";

const both = { gamertag: "MasterChief", code: "123456" };

describe("sign in with a code: the field list", () => {
  test("arrives on GAMERTAG, or on CONTINUE when both fields hold a value", () => {
    expect(arriveRow(EMPTY_VALUES)).toBe(0);
    expect(arriveRow({ gamertag: "MasterChief", code: "" })).toBe(0);
    expect(arriveRow(both)).toBe(CONTINUE_ROW);
  });

  test("A on a field opens its keyboard with its text, title and hidden input", () => {
    expect(selectRow(0, both)).toEqual({ kind: "keyboard", field: "gamertag", title: "ENTER GAMERTAG", text: "MasterChief", keyboard: FIELD_KEYBOARD.gamertag.field });
    const code = selectRow(1, both);
    expect(code.kind === "keyboard" && code.keyboard.autocomplete).toBe("one-time-code");
    expect(code.kind === "keyboard" && code.title).toBe("ENTER SIGN-IN CODE");
  });

  test("DONE puts the value in and moves the highlight on: GAMERTAG, SIGN-IN CODE, CONTINUE", () => {
    expect(keyboardDone("gamertag", " MasterChief ", EMPTY_VALUES)).toEqual({ kind: "fields", values: { gamertag: "MasterChief", code: "" }, row: 1 });
    expect(keyboardDone("code", "123-456", { gamertag: "MasterChief", code: "" })).toEqual({ kind: "fields", values: both, row: CONTINUE_ROW });
  });

  test("the code shows in the clear, as two groups of three", () => {
    expect(shownValues(both)).toEqual(["MasterChief", "123 456"]);
    expect(shownValues({ gamertag: "", code: "12" })).toEqual(["", "12"]);
  });
});

describe("sign in with a code: where each error returns to", () => {
  test("a refused field on DONE reopens its keyboard", () => {
    expect(keyboardDone("gamertag", "1abc", EMPTY_VALUES)).toEqual({ kind: "tell", text: "That gamertag won't work: must start with a letter.", then: { kind: "keyboard", field: "gamertag" } });
    expect(keyboardDone("code", "12345", EMPTY_VALUES)).toEqual({ kind: "tell", text: "The code is 6 digits.", then: { kind: "keyboard", field: "code" } });
  });

  test("CONTINUE with an empty field returns to that field", () => {
    expect(continueStep(EMPTY_VALUES)).toEqual({ kind: "tell", text: "Enter your gamertag.", then: { kind: "fields", row: 0 } });
    expect(continueStep({ gamertag: "MasterChief", code: "" })).toEqual({ kind: "tell", text: "Enter your sign-in code.", then: { kind: "fields", row: 1 } });
  });

  test("CONTINUE with a filled but refused field (an autofill) returns to it", () => {
    expect(continueStep({ gamertag: "Master  Chief", code: "123456" })).toMatchObject({ kind: "tell", then: { kind: "fields", row: 0 } });
    expect(continueStep({ gamertag: "MasterChief", code: "12a456" })).toMatchObject({ kind: "tell", then: { kind: "fields", row: 1 } });
  });

  test("CONTINUE with both fields good submits the trimmed gamertag and the digits", () => {
    expect(continueStep({ gamertag: "MasterChief ", code: "123 456" })).toEqual({ kind: "submit", gamertag: "MasterChief", code: "123456" });
    expect(selectRow(CONTINUE_ROW, both)).toEqual({ kind: "submit", gamertag: "MasterChief", code: "123456" });
  });

  const refused = (status: number, msg?: string) => recoverFailed(new RecoverError(status, "x", recoverMessage(status, "MasterChief", msg)));

  test("403: the code didn't work, back on SIGN-IN CODE", () => {
    expect(refused(403)).toEqual({ kind: "tell", text: "That code didn't work. Check it, or MasterChief may not have a sign-in code set up.", then: { kind: "fields", row: 1 } });
  });
  test("404: no such gamertag, back on GAMERTAG", () => {
    expect(refused(404)).toEqual({ kind: "tell", text: "There's no MasterChief on this server.", then: { kind: "fields", row: 0 } });
  });
  test("429: too many wrong codes, back to the List", () => {
    expect(refused(429)).toEqual({ kind: "tell", text: "Too many wrong codes. Wait a few minutes, then try again.", then: { kind: "list" } });
  });
  test("400: the server refused the request, back on SIGN-IN CODE", () => {
    expect(refused(400, "bad nonce")).toEqual({ kind: "tell", text: "The server refused the request: bad nonce.", then: { kind: "fields", row: 1 } });
  });
  test("another HTTP error, back on CONTINUE", () => {
    expect(refused(500, "boom")).toEqual({ kind: "tell", text: "Couldn't sign in (HTTP 500): boom.", then: { kind: "fields", row: CONTINUE_ROW } });
  });
  test("a network failure, back on CONTINUE", () => {
    expect(recoverFailed(new TypeError("Failed to fetch"))).toEqual({ kind: "tell", text: "Couldn't sign in: Failed to fetch.", then: { kind: "fields", row: CONTINUE_ROW } });
  });
  test("plain HTTP to a server that isn't loopback, back to the List", () => {
    expect(recoverFailed(new Error("Live credentials require HTTPS or loopback"))).toEqual({ kind: "tell", text: "Live credentials require HTTPS or loopback.", then: { kind: "list" } });
  });
  test("the client's own checks: the field they name", () => {
    expect(recoverFailed(new RecoverError(0, "invalid", "That gamertag won't work: 1 to 15 characters."))).toMatchObject({ then: { kind: "fields", row: 0 } });
    expect(recoverFailed(new RecoverError(0, "invalid", "Check the code: the code is 6 digits."))).toMatchObject({ then: { kind: "fields", row: 1 } });
  });
});

describe("sign in with a code: a password manager's fill", () => {
  test("fills the other field; with both filled the highlight goes to CONTINUE", () => {
    expect(filled("code", "123-456", { gamertag: "MasterChief", code: "" }, 0)).toEqual({ values: both, row: CONTINUE_ROW });
    expect(filled("username", "MasterChief", EMPTY_VALUES, 1)).toEqual({ values: { gamertag: "MasterChief", code: "" }, row: 1 });
    expect(filled("invite", "x", EMPTY_VALUES, 0)).toBeNull();
  });
});
