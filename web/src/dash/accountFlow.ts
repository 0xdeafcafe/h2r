// The account flows on the 3D dashboard as a pure machine
// (docs/live/web/xdash/accounts.md, "Sign in with a code"; the account
// design's screen sequence): each step says what the screens do next, and
// where an error's OK returns to, so the tests run it without the canvas.
// Dashboard.tsx runs the steps against the replica (XdashMenu: the field
// list, the keyboard, Wait and the message) and the site's API
// (state/recovery.ts `recoverAccount`, state/account.ts `signUp`): the
// sign-in code path, then the create path.

import { gamertagError, SignUpError } from "../state/account";
import { codeError, normalizeCode, RecoverError } from "../state/recovery";
import type { KeyboardField } from "./keyboardInput";
import { KEYBOARD_FIELDS } from "./keyboardInput";

/** The field list's fields, top to bottom; CONTINUE is the row after them. */
export type FieldName = "gamertag" | "code";
export const FIELDS: readonly FieldName[] = ["gamertag", "code"];
export const CONTINUE_ROW = FIELDS.length;

/** What the fields hold: the gamertag as typed, the code as its digits. */
export interface FieldValues { gamertag: string; code: string }
export const EMPTY_VALUES: FieldValues = { gamertag: "", code: "" };

/** The keyboard each field opens [design] (the keyboard's uses table): its
 * title and the hidden input's field (autocomplete, limit, input mode). */
export const FIELD_KEYBOARD: Record<FieldName, { title: string; field: KeyboardField }> = {
  gamertag: { title: "ENTER GAMERTAG", field: KEYBOARD_FIELDS.username },
  code: { title: "ENTER SIGN-IN CODE", field: KEYBOARD_FIELDS.code },
};

/** The fields' inputs, top to bottom: typed in place on the field list
 * with a keyboard and mouse (keyboardInput.ts `inline`), the same inputs the
 * keyboard edits, so a password manager fills both at once. */
export const FIELD_INPUTS: readonly KeyboardField[] = FIELDS.map((f) => FIELD_KEYBOARD[f].field);

/** Where the flow lands: the field list on a row, a field's keyboard
 * reopened (its text wholly selected), or the List on SIGN IN WITH A CODE. */
export type Target =
  | { kind: "fields"; row: number }
  | { kind: "keyboard"; field: FieldName }
  | { kind: "list" };

/** The next step for the page. */
export type Step =
  | { kind: "keyboard"; field: FieldName; title: string; text: string; keyboard: KeyboardField }
  /** TellUser with the error sound; OK goes to `then`. */
  | { kind: "tell"; text: string; then: Target }
  /** The field list with these values, the highlight on `row`. */
  | { kind: "fields"; values: FieldValues; row: number }
  /** Wait over the level while the server is asked. */
  | { kind: "submit"; gamertag: string; code: string };

/** What a field's value bar shows: the gamertag as typed; the code in the
 * clear, its six digits as two groups (the code is on screen only while it
 * is typed, as the capture shows a card number). */
export function shownValue(field: FieldName, v: FieldValues): string {
  const s = v[field];
  return field === "code" && /^\d{6}$/.test(s) ? `${s.slice(0, 3)} ${s.slice(3)}` : s;
}

/** The value bars' words, top to bottom. */
export const shownValues = (v: FieldValues): string[] => FIELDS.map((f) => shownValue(f, v));

/** The highlight on arriving at the field list: CONTINUE when both fields
 * hold a value, else GAMERTAG [design] (the field list's parts table). */
export function arriveRow(v: FieldValues): number {
  return v.gamertag && v.code ? CONTINUE_ROW : 0;
}

/** The keyboard over a field: its text loaded (and wholly selected). */
export function keyboardFor(field: FieldName, v: FieldValues): Step {
  const k = FIELD_KEYBOARD[field];
  return { kind: "keyboard", field, title: k.title, text: v[field], keyboard: k.field };
}

/** A on a row: a field's keyboard, or CONTINUE's checks. */
export function selectRow(row: number, v: FieldValues): Step {
  const f = FIELDS[row];
  return f ? keyboardFor(f, v) : continueStep(v);
}

/** The local check DONE runs on a field's text [site] (state/account.ts
 * `gamertagError`, state/recovery.ts `codeError`): the message, or null. */
export function fieldError(field: FieldName, text: string): string | null {
  if (field === "gamertag") { const bad = gamertagError(text.trim()); return bad ? `That gamertag won't work: ${bad}.` : null; }
  return codeError(text) ? "The code is 6 digits." : null;
}

/** DONE on a field's keyboard: a failed check tells and reopens the same
 * keyboard; else the value goes in and the highlight moves to the next row,
 * GAMERTAG to SIGN-IN CODE to CONTINUE [owner's decision]. */
export function keyboardDone(field: FieldName, text: string, v: FieldValues): Step {
  const bad = fieldError(field, text);
  if (bad) return { kind: "tell", text: bad, then: { kind: "keyboard", field } };
  const values = { ...v, [field]: field === "code" ? normalizeCode(text) : text.trim() };
  return { kind: "fields", values, row: FIELDS.indexOf(field) + 1 };
}

/** A field typed in place (or filled there): the values with its text as
 * typed (CONTINUE's checks trim and normalize it), or null for no field or
 * no change. */
export function fieldTyped(row: number, text: string, v: FieldValues): FieldValues | null {
  const f = FIELDS[row];
  if (!f || v[f] === text) return null;
  return { ...v, [f]: text };
}

/** Enter in a field typed in place: DONE's check on its text (a refusal
 * tells and returns to the same field), else the value goes in, trimmed or
 * normalized, and the highlight (and the focus) moves to the next row. An
 * empty field passes on: CONTINUE asks for it. */
export function fieldEnter(field: FieldName, v: FieldValues): Step {
  const row = FIELDS.indexOf(field);
  if (!v[field].trim()) return { kind: "fields", values: { ...v, [field]: "" }, row: row + 1 };
  const bad = fieldError(field, v[field]);
  if (bad) return { kind: "tell", text: bad, then: { kind: "fields", row } };
  return { kind: "fields", values: { ...v, [field]: field === "code" ? normalizeCode(v[field]) : v[field].trim() }, row: row + 1 };
}

/** A on CONTINUE: an empty or refused field tells and returns to it, else submit. */
export function continueStep(v: FieldValues): Step {
  if (!v.gamertag) return { kind: "tell", text: "Enter your gamertag.", then: { kind: "fields", row: 0 } };
  if (!v.code) return { kind: "tell", text: "Enter your sign-in code.", then: { kind: "fields", row: 1 } };
  // A password manager's fill skips DONE's checks: the same checks here.
  for (const [i, f] of FIELDS.entries()) {
    const bad = fieldError(f, v[f]);
    if (bad) return { kind: "tell", text: bad, then: { kind: "fields", row: i } };
  }
  return { kind: "submit", gamertag: v.gamertag.trim(), code: normalizeCode(v.code) };
}

/** The words for the transport refusal (api/server.ts `requireCredentialTransport`). */
const TRANSPORT = "Live credentials require HTTPS or loopback";

/** A refused or failed sign-in: the message and where OK returns to
 * [design] (the message's error table): 403 and 400 on SIGN-IN CODE, 404 on
 * GAMERTAG, 429 and plain HTTP to the List, the rest on CONTINUE. The words
 * are the site's (state/recovery.ts `recoverMessage`). */
export function recoverFailed(err: unknown): { kind: "tell"; text: string; then: Target } {
  const tell = (text: string, then: Target) => ({ kind: "tell" as const, text, then });
  if (err instanceof RecoverError) {
    switch (err.status) {
      case 403: case 400: return tell(err.message, { kind: "fields", row: 1 });
      case 404: return tell(err.message, { kind: "fields", row: 0 });
      case 429: return tell(err.message, { kind: "list" });
      case 0: return tell(err.message, { kind: "fields", row: err.message.startsWith("That gamertag") ? 0 : 1 });
      default: return tell(err.message, { kind: "fields", row: CONTINUE_ROW });
    }
  }
  const msg = err instanceof Error ? err.message : String(err);
  if (msg === TRANSPORT) return tell(`${TRANSPORT}.`, { kind: "list" });
  return tell(`Couldn't sign in: ${msg}.`, { kind: "fields", row: CONTINUE_ROW });
}

/** A password manager filled a field that isn't the keyboard's: the value
 * goes in; the highlight moves to CONTINUE once both hold one [design]
 * (the hidden input, "Autofill"). */
export function filled(name: string, value: string, v: FieldValues, row: number): { values: FieldValues; row: number } | null {
  const field: FieldName | null = name === KEYBOARD_FIELDS.username.name ? "gamertag" : name === KEYBOARD_FIELDS.code.name ? "code" : null;
  if (!field) return null;
  const values = { ...v, [field]: field === "code" ? normalizeCode(value) : value.trim() };
  return { values, row: values.gamertag && values.code ? CONTINUE_ROW : row };
}

// The create path (docs/live/web/xdash/code.md, "Create account"; the
// account design's screen sequence): CHOOSE A GAMERTAG, ENTER INVITE CODE
// when the server needs one, CREATE ACCOUNT? on the code level, then Wait
// and the server's answer. Dashboard.tsx runs it with state/account.ts
// `signUp`.

/** What the create path holds: the gamertag and the invite code as typed. */
export interface CreateValues { gamertag: string; invite: string }
export const EMPTY_CREATE: CreateValues = { gamertag: "", invite: "" };

/** The create path's keyboards [design] (the keyboard's uses table). */
export type CreateField = "gamertag" | "invite";
export const CREATE_KEYBOARD: Record<CreateField, { title: string; field: KeyboardField }> = {
  gamertag: { title: "CHOOSE A GAMERTAG", field: KEYBOARD_FIELDS.username },
  invite: { title: "ENTER INVITE CODE", field: KEYBOARD_FIELDS.invite },
};

/** Where the create path lands: a keyboard over the List (its text wholly
 * selected), CREATE ACCOUNT? on the code level with a button highlighted
 * (0 YES), or the List on NEW ACCOUNT. */
export type CreateTarget =
  | { kind: "keyboard"; field: CreateField }
  | { kind: "confirm"; selected: 0 | 1 }
  | { kind: "list" };

export type CreateStep =
  | { kind: "keyboard"; field: CreateField; title: string; text: string; keyboard: KeyboardField }
  /** TellUser with the error sound; OK goes to `then`. */
  | { kind: "tell"; text: string; then: CreateTarget }
  /** Fly to the code level's CREATE ACCOUNT?, `selected` highlighted. */
  | { kind: "confirm"; values: CreateValues; selected: 0 | 1 }
  /** Fly back to the List on NEW ACCOUNT, then reopen the gamertag keyboard. */
  | { kind: "back"; values: CreateValues }
  /** Wait over the level while the server is asked. */
  | { kind: "submit"; gamertag: string; invite: string | undefined };

/** A create keyboard with its text loaded (and wholly selected). */
export function createKeyboard(field: CreateField, v: CreateValues): CreateStep {
  const k = CREATE_KEYBOARD[field];
  return { kind: "keyboard", field, title: k.title, text: v[field], keyboard: k.field };
}

/** DONE on a create keyboard [design]: the gamertag's local check, then the
 * invite keyboard when the server is invite only or its answer is missing
 * (`inviteOnly` not false), else CREATE ACCOUNT? with YES highlighted; the
 * invite code must not be empty. A failed check tells and reopens the same
 * keyboard. */
export function createKeyboardDone(field: CreateField, text: string, v: CreateValues, inviteOnly: boolean | null): CreateStep {
  if (field === "gamertag") {
    const bad = fieldError("gamertag", text);
    if (bad) return { kind: "tell", text: bad, then: { kind: "keyboard", field } };
    const values = { ...v, gamertag: text.trim() };
    return inviteOnly === false ? { kind: "confirm", values, selected: 0 } : createKeyboard("invite", values);
  }
  const invite = text.trim();
  if (!invite) return { kind: "tell", text: "Enter your invite code.", then: { kind: "keyboard", field } };
  return { kind: "confirm", values: { ...v, invite }, selected: 0 };
}

/** A on CREATE ACCOUNT?: YES (0) submits; NO (1) is B [owner's decision]:
 * back to the List, the gamertag keyboard reopened with the text. */
export function confirmAnswer(button: 0 | 1, v: CreateValues): CreateStep {
  return button === 0 ? { kind: "submit", gamertag: v.gamertag, invite: v.invite || undefined } : { kind: "back", values: v };
}

/** What follows the flight back to the List: the gamertag keyboard, its text
 * the gamertag as typed. */
export const afterBack = (v: CreateValues): CreateStep => createKeyboard("gamertag", v);

/** A refused or failed sign-up: the message and where OK returns to
 * [design] (the message's error table). An invite refusal (403, the
 * server's "invite: ..." and "this server needs an invite code") reopens
 * the invite keyboard; plain HTTP off loopback goes to the List; a network
 * failure goes back to CREATE ACCOUNT? on YES to retry; every other HTTP
 * refusal (409 taken, 400, 429, 403 banned) reopens the gamertag keyboard.
 * The words are state/account.ts `signUp`'s. */
export function createFailed(err: unknown): { kind: "tell"; text: string; then: CreateTarget } {
  const tell = (text: string, then: CreateTarget) => ({ kind: "tell" as const, text, then });
  const sentence = (s: string) => { const t = s.trim(); return /[.!?]$/.test(t) ? t : `${t}.`; };
  if (err instanceof SignUpError) {
    const text = sentence(err.message[0]!.toUpperCase() + err.message.slice(1));
    if (err.code === "forbidden" && /invite/i.test(err.message)) return tell(text, { kind: "keyboard", field: "invite" });
    return tell(text, { kind: "keyboard", field: "gamertag" });
  }
  const msg = err instanceof Error ? err.message : String(err);
  if (msg === TRANSPORT) return tell(`${TRANSPORT}.`, { kind: "list" });
  return tell(`Couldn't sign up: ${msg}.`, { kind: "confirm", selected: 0 });
}

// SIGN-IN CODE (docs/live/web/xdash/code.md, "Sign-in code"; the account
// design's section 7 and Q3): the code level's `code` state, after a sign-up
// (first look) or opened from the signed-in account (`Dashboard.tsx`
// `openCodePanel`). SHOW reveals the code for 30 s, COPY copies its digits,
// APP shows or hides the authenticator setup (the QR on the orb, the secret
// in the hint), NEW makes a new code (asking first when there is one); B on
// first look asks whether the code is saved, NO highlighted.

/** How long COPY reads COPIED after a copy, ms [by-eye] (retail has
 * no copy). */
export const COPIED_MS = 2000;

/** The post-code question [owner's decision] (Q3; mock code-confirm). */
export const SAVED_QUESTION = "Have you saved your sign-in code? It's how you sign in on another device.";

/** NEW's question when a code exists (account-page design, NEW CODE; the 2D
 * page's words), NO highlighted. */
export const NEW_CODE_QUESTION = "Make a new sign-in code? The current one stops working in every authenticator app it's in.";

export type CodeStep =
  /** AskQuestion over the panel, `defaultButton` highlighted. */
  | { kind: "ask"; text: string; defaultButton: "yes" | "no" }
  /** Off the panel: home on first look, else back where it was opened from. */
  | { kind: "leave" }
  /** The panel stays, the code on it. */
  | { kind: "stay" }
  | { kind: "reveal" }
  | { kind: "copy" }
  /** The authenticator setup shown or hidden. */
  | { kind: "app" }
  /** NEW: `ask` first when a code would be replaced, else make one. */
  | { kind: "new"; ask: boolean };

/** A on a button: SHOW (0) reveals, COPY (1) copies, APP (2) toggles the
 * setup, NEW (3) makes a new code (`hasCode`: one exists, so it asks). */
export function codeButton(button: number, hasCode = true): CodeStep {
  switch (button) {
    case 0: return { kind: "reveal" };
    case 1: return { kind: "copy" };
    case 2: return { kind: "app" };
    default: return { kind: "new", ask: hasCode };
  }
}

/** B, or leaving the panel: on first look the question, NO highlighted (the
 * retail passcode error's default, LT.xap:142); later straight off. */
export const codeBack = (firstLook: boolean): CodeStep =>
  firstLook ? { kind: "ask", text: SAVED_QUESTION, defaultButton: "no" } : { kind: "leave" };

/** The question's answer: YES leaves (home, signed in), NO (and B, which the
 * message turns into NO) stays on the code. */
export const savedAnswer = (answer: "yes" | "no"): CodeStep => (answer === "yes" ? { kind: "leave" } : { kind: "stay" });
