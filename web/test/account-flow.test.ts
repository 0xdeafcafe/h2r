import { describe, expect, test } from "bun:test";
import {
  afterBack, arriveRow, confirmAnswer, CONTINUE_ROW, createFailed, createKeyboard, createKeyboardDone, EMPTY_CREATE, continueStep, EMPTY_VALUES, FIELD_KEYBOARD, filled, keyboardDone, recoverFailed, selectRow, shownValues,
} from "../src/dash/accountFlow";
import { codeBack, codeButton, NEW_CODE_QUESTION, savedAnswer, SAVED_QUESTION } from "../src/dash/accountFlow";
import { createMessage } from "../src/xdash/message";
import { SignUpError } from "../src/state/account";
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

describe("create account", () => {
  const tag = { gamertag: "BlueOneTrunk", invite: "" };

  test("CHOOSE A GAMERTAG goes to CREATE ACCOUNT? on YES, or the invite keyboard first", () => {
    expect(createKeyboard("gamertag", EMPTY_CREATE)).toMatchObject({ kind: "keyboard", title: "CHOOSE A GAMERTAG", text: "", keyboard: { name: "username" } });
    expect(createKeyboardDone("gamertag", " BlueOneTrunk ", EMPTY_CREATE, false)).toEqual({ kind: "confirm", values: tag, selected: 0 });
    for (const inviteOnly of [true, null]) {
      expect(createKeyboardDone("gamertag", "BlueOneTrunk", EMPTY_CREATE, inviteOnly)).toMatchObject({ kind: "keyboard", field: "invite", title: "ENTER INVITE CODE", keyboard: { name: "invite" } });
    }
    expect(createKeyboardDone("invite", " K7Q-2MX ", tag, true)).toEqual({ kind: "confirm", values: { ...tag, invite: "K7Q-2MX" }, selected: 0 });
  });

  test("a failed check tells and reopens the same keyboard", () => {
    expect(createKeyboardDone("gamertag", "1abc", EMPTY_CREATE, false)).toEqual({ kind: "tell", text: "That gamertag won't work: must start with a letter.", then: { kind: "keyboard", field: "gamertag" } });
    expect(createKeyboardDone("invite", "  ", tag, true)).toEqual({ kind: "tell", text: "Enter your invite code.", then: { kind: "keyboard", field: "invite" } });
  });

  test("YES submits; NO and B fly back to the List and reopen the gamertag keyboard with the text", () => {
    expect(confirmAnswer(0, tag)).toEqual({ kind: "submit", gamertag: "BlueOneTrunk", invite: undefined });
    expect(confirmAnswer(0, { ...tag, invite: "K7Q" })).toEqual({ kind: "submit", gamertag: "BlueOneTrunk", invite: "K7Q" });
    const back = confirmAnswer(1, tag);
    expect(back).toEqual({ kind: "back", values: tag });
    expect(afterBack(tag)).toMatchObject({ kind: "keyboard", field: "gamertag", title: "CHOOSE A GAMERTAG", text: "BlueOneTrunk" });
  });

  test("each refusal returns to its step", () => {
    const at = (e: unknown) => createFailed(e);
    expect(at(new SignUpError("conflict", "Someone already has that gamertag."))).toEqual({ kind: "tell", text: "Someone already has that gamertag.", then: { kind: "keyboard", field: "gamertag" } });
    expect(at(new SignUpError("invalid", "That gamertag won't work: 1 to 15 characters."))!.then).toEqual({ kind: "keyboard", field: "gamertag" });
    expect(at(new SignUpError("rate_limited", "slow down"))).toEqual({ kind: "tell", text: "Slow down.", then: { kind: "keyboard", field: "gamertag" } });
    expect(at(new SignUpError("forbidden", "this server needs an invite code"))).toEqual({ kind: "tell", text: "This server needs an invite code.", then: { kind: "keyboard", field: "invite" } });
    expect(at(new SignUpError("forbidden", "invite: no such code"))!.then).toEqual({ kind: "keyboard", field: "invite" });
    expect(at(new SignUpError("forbidden", "invite already used"))!.then).toEqual({ kind: "keyboard", field: "invite" });
    expect(at(new Error("Live credentials require HTTPS or loopback"))).toEqual({ kind: "tell", text: "Live credentials require HTTPS or loopback.", then: { kind: "list" } });
    expect(at(new TypeError("Failed to fetch"))).toEqual({ kind: "tell", text: "Couldn't sign up: Failed to fetch.", then: { kind: "confirm", selected: 0 } });
  });
});

describe("SIGN-IN CODE: the post-code question", () => {
  // The message's words are painted on canvases: a stand-in, as only the
  // highlight and the answers matter here (xdash-message.test.ts's).
  const ctx: object = new Proxy({}, { get: (_t, k) => (k === "measureText" ? () => ({ width: 10, actualBoundingBoxAscent: 5, actualBoundingBoxDescent: 1 }) : () => ctx), set: () => true });
  (globalThis as { document?: unknown }).document ??= { createElement: () => ({ width: 1, height: 1, getContext: () => ctx, style: {} }) };
  // The flow's steps run against the real message overlay (message.ts).
  const ask = () => {
    const step = codeBack(true);
    expect(step).toEqual({ kind: "ask", text: SAVED_QUESTION, defaultButton: "no" });
    const m = createMessage();
    if (step.kind === "ask") m.ask(step.text, step.defaultButton, 0);
    return m;
  };
  const answer = (r: { answer: string | null }) => savedAnswer(r.answer === "yes" ? "yes" : "no");

  test("B on first look opens AskQuestion with the saved-code words and NO selected", () => {
    const m = ask();
    expect(m.kind).toBe("ask");
    expect(m.text).toBe("Have you saved your sign-in code? It's how you sign in on another device.");
    expect(m.selected).toBe("no");
  });

  test("A on NO stays on the code, and so does B", () => {
    expect(answer(ask().act("select", 1))).toEqual({ kind: "stay" });
    expect(answer(ask().act("back", 1))).toEqual({ kind: "stay" });
  });

  test("YES leaves", () => {
    const m = ask();
    expect(m.act("left", 1).answer).toBeNull();
    expect(m.selected).toBe("yes");
    expect(answer(m.act("select", 2))).toEqual({ kind: "leave" });
  });

  test("B later (not first look) leaves without asking; SHOW reveals, COPY copies, APP toggles the setup, NEW asks only when a code exists", () => {
    expect(codeBack(false)).toEqual({ kind: "leave" });
    expect(codeButton(0)).toEqual({ kind: "reveal" });
    expect(codeButton(1)).toEqual({ kind: "copy" });
    expect(codeButton(2)).toEqual({ kind: "app" });
    expect(codeButton(3, true)).toEqual({ kind: "new", ask: true });
    expect(codeButton(3, false)).toEqual({ kind: "new", ask: false });
    expect(NEW_CODE_QUESTION).toContain("stops working");
  });
});
