// The on-screen keyboard's hidden input (docs/live/web/xdash/overlays.md,
// "The hidden input"; the account design's "The hidden input"): a real
// <form> and <input> behind the 3D keyboard, so the browser's typing, paste,
// IME, undo and password-manager autofill work, and a phone's system
// keyboard rises on a tap on the text line. The input sits over the 3D edit
// line, its text and caret transparent; the 3D line mirrors its value and
// caret (keyboard.ts `mirror`), and the 3D keys and the pad write through it
// (keyboard.ts `onChange`). Unseen buttons over the 3D keys take the pointer
// without taking the focus. The canvas stays aria-hidden: the form is what a
// screen reader and a password manager see.

import { keyboardPadHeld, type KeyboardCue, type KeyboardInput, type KeyboardState } from "../xdash/keyboard";
import { ownedPads } from "../lib/pads";
import type { Xdash } from "../xdash/scene";

/** A field the keyboard edits: the input's name, label and hints. */
export interface KeyboardField {
  name: string;
  /** The input's label (what a password manager and a screen reader read). */
  label: string;
  autocomplete: string;
  inputMode?: "text" | "numeric";
  /** The field's limit, shorter than the keyboard's 31. */
  maxLength?: number;
  autocapitalize?: "off" | "none" | "sentences";
  spellcheck?: boolean;
}

/** The account flows' fields [design] (account design, the keyboard's uses
 * table): a gamertag is a username, a sign-in code a one-time code. */
export const KEYBOARD_FIELDS = {
  username: { name: "username", label: "Gamertag", autocomplete: "username", maxLength: 15, autocapitalize: "off", spellcheck: false },
  code: { name: "code", label: "Sign-in code", autocomplete: "one-time-code", inputMode: "numeric", maxLength: 9, autocapitalize: "off", spellcheck: false },
  invite: { name: "invite", label: "Invite code", autocomplete: "off", autocapitalize: "off", spellcheck: false },
  text: { name: "text", label: "Text", autocomplete: "off" },
} as const satisfies Record<string, KeyboardField>;

// ---- the mirroring (pure: web/test/xdash-keyboard-input.test.ts) ----

/** A code point index in `text` as a UTF-16 index (the input's units). */
export function unitsOf(text: string, cp: number): number {
  let u = 0, i = 0;
  for (const c of text) { if (i++ >= cp) break; u += c.length; }
  return u;
}

/** A UTF-16 index in `text` as a code point index (the model's units); an
 * index inside a pair counts the pair as passed. */
export function codePointsOf(text: string, units: number): number {
  let u = 0, i = 0;
  for (const c of text) { if (u >= units) break; u += c.length; i++; }
  return i;
}

/** What the 3D line shows for an input's value and selection: the caret at
 * the selection's focus end in code points, or null (retail's cursor -1)
 * when the whole of a non-empty value is selected. */
export function mirrorOf(value: string, start: number, end: number, backward = false): { value: string; caret: number | null } {
  if (value.length > 0 && Math.min(start, end) === 0 && Math.max(start, end) >= value.length) return { value, caret: null };
  return { value, caret: codePointsOf(value, backward ? start : end) };
}

/** The input's selection for the model's text and cursor: the whole value
 * for -1, else the caret, in UTF-16 units. */
export function selectionFor(text: string, cursor: number): [number, number] {
  if (cursor < 0) return [0, text.length];
  const u = unitsOf(text, cursor);
  return [u, u];
}

/** An `input` event a password manager or the browser's autofill makes: a
 * replacement, or one with no input type. */
export function isFill(inputType: string | undefined | null): boolean {
  return !inputType || inputType === "insertReplacementText";
}

/** The sounds an edit typed into the input plays [by-eye: the account
 * design's keyboard table]: Stroke 2 for each accepted insert or delete, the
 * error sound for one the field's limit refuses; nothing for a fill or
 * history. */
export function typedCues(inputType: string | undefined | null, refused: boolean): KeyboardCue[] {
  if (refused) return ["error"];
  if (isFill(inputType) || inputType!.startsWith("history")) return [];
  return inputType!.startsWith("insert") || inputType!.startsWith("delete") ? ["stroke2"] : [];
}

/** Whether an insert of `data` over the selection would pass `max` code points. */
export function overLimit(value: string, start: number, end: number, data: string, max: number): boolean {
  const kept = [...value.slice(0, Math.min(start, end))].length + [...value.slice(Math.max(start, end))].length;
  return kept + [...data].length > max;
}

// ---- the page's part ----

export interface KeyboardInputMount {
  /** ShowKeyboard over the field: the title, the text to start from (wholly
   * selected) and the field (its limit, name and autocomplete). Focuses the
   * input on a fine pointer; on a coarse one a tap on the line does. */
  open(o: { title: string; text?: string; field?: KeyboardField }): void;
  /** A pad's input, written through the input (refused while an IME composes). */
  pad(i: KeyboardInput): void;
  /** The live input. */
  readonly input: HTMLInputElement;
  /** Lay the input and the key buttons over the 3D ones again. */
  layout(): void;
  dispose(): void;
}

const HIDDEN = "position:absolute;width:1px;height:1px;overflow:hidden;clip-path:inset(50%);white-space:nowrap";
// Transparent, but real and visible-sized: IME, autofill and assistive tech
// need a field with a box. 16px keeps iOS from zooming in on focus.
const FIELD = "position:absolute;margin:0;padding:0;border:0;outline:none;background:none;color:transparent;caret-color:transparent;font-size:16px;pointer-events:auto;box-sizing:border-box;-webkit-tap-highlight-color:transparent";

/** Mount the hidden input in `host` (positioned, the canvas's size) for
 * `x`'s keyboard. `fields` are the flow's fields, all in the form so a
 * password manager sees the whole of it; `finished` hears DONE's text or a
 * cancel; `filled` hears an autofill of a field that is not the live one. */
export function mountKeyboardInput(o: {
  host: HTMLElement;
  x: Xdash;
  clock: () => number;
  cue?: (c: KeyboardCue) => void;
  fields?: KeyboardField[];
  finished?: (outcome: { kind: "done"; text: string } | { kind: "cancel" }) => void;
  filled?: (name: string, value: string) => void;
  /** A coarse pointer (a phone): no focus on open. By default, the media query's. */
  coarse?: boolean;
}): KeyboardInputMount {
  const { host, x } = o;
  const kb = x.keyboard;
  const coarse = o.coarse ?? matchMedia("(pointer: coarse)").matches;
  const uid = Math.random().toString(36).slice(2, 8);
  const play = (cues: KeyboardCue[]) => { for (const c of cues) o.cue?.(c); };

  const form = document.createElement("form");
  form.autocomplete = "on";
  form.hidden = true;
  form.dataset.xdashKeyboard = "";
  form.style.cssText = "position:absolute;inset:0;pointer-events:none;margin:0";
  const hint = document.createElement("p");
  hint.id = `xdash-kb-hint-${uid}`;
  hint.textContent = "Enter to finish, Escape to cancel.";
  hint.style.cssText = HIDDEN;
  form.append(hint);

  const inputs = new Map<string, HTMLInputElement>();
  const labels = new Map<string, HTMLLabelElement>();
  const addField = (f: KeyboardField) => {
    if (inputs.has(f.name)) return inputs.get(f.name)!;
    const el = document.createElement("input");
    el.id = `xdash-kb-${f.name}-${uid}`;
    el.type = "text";
    el.style.cssText = FIELD;
    const label = document.createElement("label");
    label.htmlFor = el.id;
    label.style.cssText = HIDDEN;
    form.append(label, el);
    inputs.set(f.name, el);
    labels.set(f.name, label);
    el.addEventListener("input", (e) => onInput(el, e as InputEvent));
    return el;
  };
  const setField = (el: HTMLInputElement, f: KeyboardField) => {
    el.name = f.name;
    el.autocomplete = f.autocomplete as AutoFill;
    el.inputMode = f.inputMode ?? "text";
    if (f.maxLength) el.maxLength = f.maxLength; else el.removeAttribute("maxlength");
    el.setAttribute("autocapitalize", f.autocapitalize ?? "sentences");
    el.spellcheck = f.spellcheck ?? true;
    labels.get(f.name)!.textContent = f.label;
  };
  for (const f of o.fields ?? []) setField(addField(f), f);

  const done = document.createElement("button");
  done.type = "submit";
  done.textContent = "Done";
  const cancel = document.createElement("button");
  cancel.type = "button";
  cancel.textContent = "Cancel";
  for (const b of [done, cancel]) { b.style.cssText = HIDDEN; b.tabIndex = -1; }
  form.append(done, cancel);

  // The 3D keys' buttons: aria-hidden (the input is what is typed in), and
  // a press never takes the focus, so the system keyboard stays up.
  const keys = document.createElement("div");
  keys.setAttribute("aria-hidden", "true");
  keys.style.cssText = "position:absolute;inset:0;pointer-events:none";
  form.append(keys);
  host.append(form);

  let field: KeyboardField = KEYBOARD_FIELDS.text;
  let live = addField(field);
  setField(live, field);
  let composing = false;
  let writing = false;
  let back: HTMLElement | null = null;
  let isShown = false;

  /** The live input into the 3D line. */
  const mirrorIn = () => {
    const m = mirrorOf(live.value, live.selectionStart ?? live.value.length, live.selectionEnd ?? live.value.length, live.selectionDirection === "backward");
    kb.mirror(m.value, m.caret);
  };
  /** The model's text and cursor out to the live input. */
  const writeOut = (s: KeyboardState) => {
    const [a, b] = selectionFor(s.text, s.cursor);
    const same = live.value === s.text && live.selectionStart === a && live.selectionEnd === b;
    if (same) return;
    writing = true;
    if (live.value !== s.text) {
      live.value = s.text;
      live.dispatchEvent(new Event("input", { bubbles: true }));
    }
    // Not on an unfocused input: Safari would focus it (and raise the
    // system keyboard on a phone).
    if (document.activeElement === live) live.setSelectionRange(a, b);
    writing = false;
  };

  function onInput(el: HTMLInputElement, e: InputEvent) {
    if (writing) return;
    if (el !== live) {
      // A password manager fills the flow's other field too.
      if (isFill(e.inputType)) o.filled?.(el.name, el.value);
      return;
    }
    mirrorIn();
    if (!composing && !e.isComposing) play(typedCues(e.inputType, false));
  }

  form.addEventListener("beforeinput", (e) => {
    const ev = e as InputEvent;
    if (ev.target !== live || composing || ev.isComposing) return;
    if (!ev.inputType.startsWith("insert") || isFill(ev.inputType)) return;
    const data = ev.data ?? ev.dataTransfer?.getData("text/plain") ?? "";
    // The field's limit refuses it: the error sound, as retail's at 31.
    if (overLimit(live.value, live.selectionStart ?? 0, live.selectionEnd ?? 0, data, kb.state.max)) play(typedCues(ev.inputType, true));
  });
  form.addEventListener("compositionstart", () => { composing = true; });
  form.addEventListener("compositionupdate", () => queueMicrotask(mirrorIn));
  form.addEventListener("compositionend", () => { composing = false; queueMicrotask(mirrorIn); });
  const onSelection = () => { if (document.activeElement === live && !writing) mirrorIn(); };
  document.addEventListener("selectionchange", onSelection);
  form.addEventListener("keyup", onSelection);
  // Focused by a tap on a phone: the text as the 3D keys left it, the caret
  // where the model has it (the tap's own caret follows in the click).
  form.addEventListener("focusin", (e) => { if (e.target === live && kb.state.cursor < 0) live.setSelectionRange(0, live.value.length); });

  const finish = (input: "done" | "back") => {
    if (composing) { play(["error"]); return; }
    const r = kb.act(input, o.clock());
    play(r.cues);
    if (r.outcome) o.finished?.(r.outcome);
  };
  form.addEventListener("submit", (e) => { e.preventDefault(); finish("done"); });
  cancel.addEventListener("click", () => finish("back"));
  form.addEventListener("keydown", (e) => {
    // Every key but these is the input's own; none reaches the page's map.
    e.stopPropagation();
    if (e.isComposing || composing) return;
    if (e.key === "Escape") { e.preventDefault(); finish("back"); }
    else if (e.key === "Enter") { e.preventDefault(); finish("done"); }
  });

  // A tap or click on the line: the caret where it lands on the 3D words.
  // On a phone this is the tap that focuses the input and raises the system
  // keyboard (open-questions Q9).
  const onLineTap = (e: MouseEvent) => {
    const r = live.getBoundingClientRect();
    if (!r.width) return;
    const c = unitsOf(live.value, kb.caretAt((e.clientX - r.left) / r.width));
    live.setSelectionRange(c, c);
    mirrorIn();
  };

  const pad = (i: KeyboardInput) => {
    if (!kb.shown) return;
    if (composing && i !== "up" && i !== "down" && i !== "left" && i !== "right") { play(["error"]); return; }
    const r = kb.act(i, o.clock());
    play(r.cues);
    if (r.outcome) o.finished?.(r.outcome);
  };

  let keyEls: HTMLButtonElement[] = [];
  const layout = () => {
    if (!kb.shown) return;
    const aspect = x.camera.aspect, tall = x.tall;
    const line = kb.lineBox(aspect, tall);
    if (line) {
      Object.assign(live.style, { left: `${line.x0 * 100}%`, top: `${line.y0 * 100}%`, width: `${(line.x1 - line.x0) * 100}%`, height: `${(line.y1 - line.y0) * 100}%` });
      // The flow's other fields sit under it, the same size, out of reach.
      for (const el of inputs.values()) if (el !== live) Object.assign(el.style, { left: live.style.left, top: live.style.top, width: live.style.width, height: live.style.height });
    }
    const targets = kb.targets(aspect, tall);
    while (keyEls.length < targets.length) {
      const el = document.createElement("button");
      el.type = "button";
      el.tabIndex = -1;
      el.style.cssText = "position:absolute;opacity:0;pointer-events:auto;cursor:pointer;border:0;padding:0;margin:0;background:none;touch-action:manipulation;-webkit-tap-highlight-color:transparent";
      el.addEventListener("pointerdown", (e) => e.preventDefault());
      el.addEventListener("mousedown", (e) => e.preventDefault());
      el.addEventListener("pointerenter", () => { const t = el.dataset; kb.point(+t.row!, +t.col!); });
      el.addEventListener("click", () => { const t = el.dataset; kb.point(+t.row!, +t.col!); pad("select"); });
      keys.append(el);
      keyEls.push(el);
    }
    targets.forEach(({ row, col, box: b }, i) => {
      const el = keyEls[i]!;
      el.dataset.row = `${row}`;
      el.dataset.col = `${col}`;
      Object.assign(el.style, { left: `${b.x0 * 100}%`, top: `${b.y0 * 100}%`, width: `${(b.x1 - b.x0) * 100}%`, height: `${(b.y1 - b.y0) * 100}%` });
    });
  };

  // A pad's buttons while the keyboard shows: the keyboard's map
  // (KEYBOARD_PAD), on each press.
  let padRaf = 0;
  let held = new Set<string>();
  const pollPads = () => {
    padRaf = 0;
    if (!kb.shown) { held = new Set(); return; }
    const now = new Set<string>();
    // Only the tab that owns the pads (lib/pads.ts): a press never types in a second window.
    for (const p of ownedPads()) if (p) for (const i of keyboardPadHeld(p)) now.add(i);
    for (const i of now) if (!held.has(i)) pad(i as KeyboardInput);
    held = now;
    padRaf = requestAnimationFrame(pollPads);
  };

  const sync = (s: KeyboardState) => {
    if (kb.shown && !isShown) {
      isShown = true;
      back = document.activeElement as HTMLElement | null;
      form.hidden = false;
      form.setAttribute("aria-label", kb.title || field.label);
      for (const el of inputs.values()) {
        const on = el === live;
        el.tabIndex = on ? 0 : -1;
        if (on) { el.removeAttribute("aria-hidden"); el.setAttribute("aria-describedby", hint.id); el.style.zIndex = "1"; }
        else { el.setAttribute("aria-hidden", "true"); el.removeAttribute("aria-describedby"); el.style.zIndex = "0"; el.style.pointerEvents = "none"; }
      }
      live.style.pointerEvents = "auto";
      live.value = s.text;
      layout();
      if (!coarse) live.focus({ preventScroll: true });
      if (!coarse) live.setSelectionRange(...selectionFor(s.text, s.cursor));
      // A pad that pressed A to open is held: its next press counts.
      held = new Set(["select"]);
      if (!padRaf) padRaf = requestAnimationFrame(pollPads);
      return;
    }
    if (!kb.shown && isShown) {
      isShown = false;
      composing = false;
      if (document.activeElement === live) live.blur();
      form.hidden = true;
      if (back?.isConnected) back.focus({ preventScroll: true });
      back = null;
      return;
    }
    if (kb.shown) writeOut(s);
  };

  live.addEventListener("click", onLineTap);
  const prev = kb.onChange;
  kb.onChange = (s) => { prev?.(s); sync(s); };
  addEventListener("resize", layout);
  if (kb.shown) sync(kb.state);

  return {
    get input() { return live; },
    open(p) {
      const f: KeyboardField = p.field ?? KEYBOARD_FIELDS.text;
      if (f !== field) {
        live.removeEventListener("click", onLineTap);
        field = f;
        live = addField(f);
        setField(live, f);
        live.addEventListener("click", onLineTap);
      }
      kb.show({ title: p.title, text: p.text ?? live.value, max: f.maxLength }, o.clock());
    },
    pad,
    layout,
    dispose() {
      cancelAnimationFrame(padRaf);
      removeEventListener("resize", layout);
      document.removeEventListener("selectionchange", onSelection);
      kb.onChange = prev;
      form.remove();
    },
  };
}
