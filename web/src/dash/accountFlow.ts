// The account flows on the 3D dashboard as a pure machine
// (docs/live/web/xdash/accounts.md, "Sign in with a code"; the account
// design's screen sequence): each step says what the screens do next, and
// where an error's OK returns to, so the tests run it without the canvas.
// Dashboard.tsx runs the steps against the replica (XdashMenu: the field
// list, the keyboard, Wait and the message) and the site's API
// (state/recovery.ts `recoverAccount`). The sign-in code path is here; the
// create path joins it in its own slice.

import { gamertagError } from "../state/account";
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
