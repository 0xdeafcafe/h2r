// The dashboard's main menu and the screens behind it (the Games screen and
// the account List): the replica of the original dashboard's (src/xdash/,
// docs/live/web/xdash.md) on a canvas behind the page, filling the window.
// It stays up across them, so going between them is the retail level change
// (the camera's flight and the crossfade). The page's own buttons sit over its bars, unseen, for the
// pointer and for screen readers (a click turns to the item and opens it;
// hovering turns nothing, so the bars never move out from under it), over
// the List's bars (hovering moves the highlight, a click is A on the bar)
// and its scroll arrows, and over the A and B pods (hovering lights the pod, a click is the button);
// the keyboard and pads drive it through Dashboard.tsx. The on-screen
// keyboard's hidden input (keyboardInput.ts) is mounted over it, for the
// flows that open the keyboard (`keyboard`), and the message's dialog
// (messageDialog.ts) for the flows' messages (`tell`). The List's field list
// (`showFields`) takes the List's buttons: one per field and CONTINUE, and,
// for a keyboard and mouse, the keyboard form's inputs over the value bars
// to type in place (`inline`; a pad's A opens the keyboard instead). The
// code level's CREATE ACCOUNT? (`confirm`) and SIGN-IN CODE (`codePanel`)
// have a button over each of their two buttons.

import * as THREE from "three";
import { For, createEffect, createSignal, on, onCleanup, onMount, type JSX } from "solid-js";
import type { AccountsInput, AccountsModel, AccountsOutcome } from "../xdash/accounts";
import { type Crop, DISC, type GamesInput, type GamesModel, type GamesOutcome } from "../xdash/games";
import { createXdash, type Xdash } from "../xdash/scene";
import { noticePlace, noticeUnit } from "../xdash/noticePlace";
import { createDashSound, type NotifyCue } from "./dashSound";
import { KEYBOARD_FIELDS, mountKeyboardInput, type KeyboardField, type KeyboardInputMount } from "./keyboardInput";
import { inputMode } from "./input";
import { mountMessageDialog } from "./messageDialog";
import type { MessageButton, MessageInput } from "../xdash/message";
import { type CodeInput, type CodeOutcome, type SignInCode } from "../xdash/code";
import type { ConfirmView } from "../xdash/confirm";
import { dashShown } from "../RoomDoor";
import { takeXdash } from "./xdashReady";
import { liveLit, pointerMoved, type LiveView } from "./liveFlow";
import "../styles/dash-xdash.css";

/** Seconds after coming out of the TV before the camera flies on to the
 * Games screen: the room's picture crossfading into this one (the view
 * transition's 0.25 s) and a beat for the eye to land. */
const FLY_AFTER = 0.35;

export interface XdashMenuApi {
  /** The A button: the select pod lights. */
  press(): void;
  /** Input on the Games screen; none while the camera moves between screens. */
  games(input: GamesInput): GamesOutcome;
  /** Input on the account List; none while the camera moves between screens. */
  accounts(input: AccountsInput): AccountsOutcome;
  /** Open the on-screen keyboard over a field (keyboardInput.ts); `finished`
   * hears DONE's text or a cancel. */
  keyboard(o: { title: string; text?: string; field?: KeyboardField }, finished: (outcome: { kind: "done"; text: string } | { kind: "cancel" }) => void): void;
  /** The List's field list in place of its rows (no flight): the value
   * bars' words, the highlighted row (the fields, then CONTINUE), and the
   * values as held, for the inputs typed in place. */
  showFields(values: readonly string[], row: number, raw?: readonly string[]): void;
  /** New values and highlight on the field list; when the focus is on the
   * list (an input typed in place, a row's button) it follows the highlight. */
  setFields(values: readonly string[], row: number, raw?: readonly string[]): void;
  /** The field list's highlighted row. */
  fieldRow(): number;
  /** A on field `row` with a keyboard or mouse (the page's last input):
   * its input focused to type in place; false with a pad, whose A opens the
   * keyboard. */
  typeIn(row: number): boolean;
  /** Back to the List's rows, the highlight on `key`'s row. */
  showList(key?: string | null): void;
  /** The Wait overlay shown or hidden. */
  wait(on: boolean): void;
  /** TellUser over the level with the error sound (none with `ok`, a
   * confirmation such as "Invitation sent"); `closed` once OK is pressed. */
  tell(text: string, closed: () => void, ok?: boolean): void;
  /** AskQuestion over the level, `defaultButton` highlighted; `answered`
   * hears YES or NO (B is NO). */
  ask(text: string, defaultButton: "yes" | "no", answered: (answer: "yes" | "no") => void): void;
  /** The code level's CREATE ACCOUNT? showing `view`, flown to from the List. */
  confirm(view: ConfirmView): void;
  /** The code level's SIGN-IN CODE showing `c` (flown to when the camera
   * is elsewhere), the highlight on `selected` when it arrives. */
  codePanel(c: SignInCode, selected?: number): void;
  /** Back to the Live level from the code level (SIGN-IN CODE left from
   * ACCOUNT): flown to, the level's words as they were. */
  toLive(): void;
  /** Input on the Live level (ACCOUNT, FRIENDS, MESSAGES and their states): up and
   * down move the highlight (on a message's own state, past the bars' ends
   * they scroll its text, as page up and down do), A picks the lit bar, B
   * backs out; none while the camera moves. */
  live(input: LiveInput): LiveOutcome;
  /** Play one of the notifications' sounds (dashSound.ts NotifyCue). */
  notify(kind: NotifyCue): void;
  /** Input on CREATE ACCOUNT? or SIGN-IN CODE; none while the camera moves. */
  code(input: CodeInput): CodeOutcome;
  /** To the List (flown to from wherever the camera is), the highlight on
   * `key`'s row; `arrived` once the camera has landed there. */
  toList(key: string | null, arrived?: () => void): void;
}

export type LiveInput = "up" | "down" | "select" | "back" | "pageUp" | "pageDown";
export type LiveOutcome = { kind: "none" } | { kind: "moved" } | { kind: "pick"; index: number; key?: string } | { kind: "back" };

/** A Live level mark's words for screen readers. */
const MARK_SAID: Record<string, string> = { invite: "game invitation", online: "online", request: "friend request" };

export default function XdashMenu(props: {
  words: readonly string[];
  labels: readonly string[];
  selected: number;
  /** The first time the menu shows: fly it in. */
  attract: boolean;
  onFocus: (i: number) => void;
  onPick: (i: number) => void;
  bind?: (api: XdashMenuApi) => void;
  /** Shown under the orb, following it. */
  children?: JSX.Element;
  /** The screen shown: the main menu, or a screen behind it ("account" is
   * the Live Today level, where ACCOUNT, FRIENDS and MESSAGES are states). */
  screen?: "menu" | "games" | "accounts" | "account";
  /** What the Live level shows (dash/liveFlow.ts `liveView`): a new `id`
   * crossfades the words (live.ts `crossfade`); the same id refreshes them
   * in place, the highlight kept on its bar's key. */
  live?: LiveView | null;
  /** The Live level's header: the gamertag and the date. */
  liveHeader?: { gamertag: string; date: string };
  /** A click on a Live level bar: A on it (the bar is highlighted first). */
  onLivePick?: () => void;
  /** What the Games screen shows. */
  games?: GamesModel;
  /** What the account List shows, and the row its highlight starts on
   * when it is flown to (accounts.ts `firstRow`). */
  accounts?: AccountsModel;
  accountsRow?: string | null;
  /** A click on a List bar: A on that row (the bar is highlighted first). */
  onAccountPick?: () => void;
  /** A click on the A or B pod: the button itself. */
  onPod?: (key: "A" | "B") => void;
  /** A password manager filled one of the keyboard form's fields. */
  onKeyboardFill?: (name: string, value: string) => void;
  /** The field list's inputs typed in place (`inline`): the inputs, by row,
   * a value typed or filled, and Enter in one. */
  fieldInputs?: readonly KeyboardField[];
  onFieldTyped?: (row: number, value: string) => void;
  onFieldEnter?: (row: number) => void;
  /** Came out of the room's TV (RoomDoor.tsx, `outOfTheRoom`): the menu
   * starts as the TV left it, already turned to the item, and the Games
   * screen is flown to once the picture has taken over from the room's. */
  fromTv?: boolean;
}) {
  // The replica the room made ahead (xdashReady.ts), or a new one.
  const made = takeXdash(props.words);
  const canvas = made?.canvas ?? document.createElement("canvas");
  canvas.className = "dx-xdash-canvas";
  canvas.setAttribute("aria-hidden", "true");
  let below!: HTMLDivElement;
  let overlay!: HTMLDivElement;
  const hits: HTMLButtonElement[] = [];
  const podHits: Partial<Record<"A" | "B", HTMLButtonElement>> = {};
  const rowHits: HTMLButtonElement[] = [];
  const arrowHits: Partial<Record<"up" | "down", HTMLButtonElement>> = {};
  const [rowsShown, setRowsShown] = createSignal<{ label: string; current: boolean }[]>([]);
  const [listState, setListState] = createSignal<"list" | "fields">("list");
  // On the code level (CREATE ACCOUNT?): its YES and NO buttons in the List's place.
  const [onCode, setOnCode] = createSignal(false);
  const [confirmShown, setConfirmShown] = createSignal<{ label: string; current: boolean }[]>([]);
  // SIGN-IN CODE's words for screen readers: the code as digits, or hidden.
  const [codeSaid, setCodeSaid] = createSignal<string | null>(null);
  const confirmHits: HTMLButtonElement[] = [];
  // The Live level's bars and arrows for the pointer and screen readers, and
  // the message area's words, read out as the highlight moves.
  const liveHits: HTMLButtonElement[] = [];
  const liveArrowHits: Partial<Record<"up" | "down", HTMLButtonElement>> = {};
  const [liveShown, setLiveShown] = createSignal<{ label: string; current: boolean }[]>([]);
  const [liveSaid, setLiveSaid] = createSignal("");
  // Called once when the camera lands from `toList`.
  let landed: (() => void) | null = null;
  let x: Xdash | null = null;
  let kb: KeyboardInputMount | null = null;
  let later: ReturnType<typeof setTimeout> | undefined;
  // Its sounds (dashSound.ts): a tick per move, a chime for A, a fall for B,
  // and air while the camera flies between the screens.
  const sound = createDashSound();
  onCleanup(() => sound.dispose());

  onMount(() => {
    const dash = made ?? createXdash(canvas, props.words);
    x = dash;
    // The page's clock, which the room's TV keeps too (src/halo2/dashboard.ts),
    // so the menu sways and drifts alike on either side of the glass.
    dash.update(performance.now() / 1000);
    dash.select(props.selected);
    // Out of the TV, the turn to the item is done already: the TV's picture had it.
    if (props.fromTv) dash.update(performance.now() / 1000 + 2);
    if (props.attract && !matchMedia("(prefers-reduced-motion: reduce)").matches) dash.attract();
    if (props.games) { dash.games().setModel(props.games); showPictures(props.games); }
    if (props.accounts) { dash.accounts().setModel(props.accounts); showEmblems(props.accounts); }
    // Straight onto the Games screen (its address loaded): no flight. Out of
    // the TV the menu shows first, as the TV had it, and the camera flies on
    // to the Games screen once the room's picture has crossfaded into this one.
    if (props.screen === "games" && props.fromTv) void dash.warm().catch(() => {});
    if (props.screen === "games" && props.fromTv) later = setTimeout(() => { if (x && props.screen === "games") { sound.cue("fly"); x.goTo("games"); } }, FLY_AFTER * 1000);
    else if (props.screen === "games") { dash.goTo("games"); dash.update(performance.now() / 1000 + 2); }
    // Straight onto the List (its address loaded): no flight.
    else if (props.screen === "accounts") { dash.goTo("accounts", props.accountsRow); dash.update(performance.now() / 1000 + 2); }
    // Straight onto the Live level (FRIENDS or MESSAGES loaded): no flight.
    else if (props.screen === "account") { dash.goTo("account"); dash.update(performance.now() / 1000 + 2); }
    // The keyboard's hidden input, with the account flows' fields in its form.
    let finished: ((r: { kind: "done"; text: string } | { kind: "cancel" }) => void) | null = null;
    const rowOf = (name: string) => (props.fieldInputs ?? []).findIndex((f) => f.name === name);
    const kbInput = mountKeyboardInput({
      host: overlay, x: dash, clock: () => performance.now() / 1000, cue: (c) => sound.cue(c),
      fields: [KEYBOARD_FIELDS.username, KEYBOARD_FIELDS.code, KEYBOARD_FIELDS.invite],
      finished: (r) => { const f = finished; finished = null; f?.(r); },
      filled: (name, value) => props.onKeyboardFill?.(name, value),
      typed: (name, value) => { const r = rowOf(name); if (r >= 0) props.onFieldTyped?.(r, value); },
      focused: (name) => { const r = rowOf(name); if (r >= 0) pointRow(r); },
      key: (name, k) => {
        const r = rowOf(name);
        if (r < 0) return false;
        if (k === "enter") { props.onFieldEnter?.(r); return true; }
        if (k === "backtab" && r === 0) return false;
        return focusRow(k === "tab" ? r + 1 : r - 1);
      },
    });
    kb = kbInput;
    onCleanup(() => { kbInput.dispose(); kb = null; });
    // The field list's fields typed in place (a pad's A opens the keyboard instead: `typeIn`).
    createEffect(() => kbInput.inline(inlineOn() ? { names: (props.fieldInputs ?? []).map((f) => f.name), label: "Sign in with a code" } : null));
    // The message's dialog: OK, YES and NO for the pointer, the keys and screen readers.
    let closed: ((answer: MessageButton) => void) | null = null;
    const answered = (a: MessageButton) => { const f = closed; closed = null; f?.(a); };
    const dialog = mountMessageDialog({ host: overlay, x: dash, clock: () => performance.now() / 1000, cue: (c) => sound.cue(c), answered });
    onCleanup(() => dialog.dispose());
    const now = () => performance.now() / 1000;
    dash.onArrive = () => { const f = landed; landed = null; f?.(); };
    /** A shown message takes the pad's and keys' input (its dialog's buttons take theirs). */
    const toMessage = (input: string): boolean => {
      if (dash.layers.owner !== dash.message.layer) return false;
      const i: MessageInput | null = input === "select" || input === "back" || input === "left" || input === "right" ? input : null;
      if (!i) return true;
      const r = dash.message.act(i, now());
      for (const c of r.cues) sound.cue(c);
      if (r.answer) answered(r.answer);
      return true;
    };
    props.bind?.({
      confirm: (view) => {
        dash.code().showConfirm(view);
        setOnCode(true);
        showConfirmRows();
        if (dash.screen !== "code") { sound.cue("fly"); dash.goTo("code"); }
      },
      codePanel: (c, selected) => {
        dash.code().showCode(c, selected);
        setOnCode(true);
        showConfirmRows();
        if (dash.screen !== "code") { sound.cue("fly"); dash.goTo("code"); }
      },
      code: (input) => {
        if (toMessage(input)) return { kind: "moved" };
        const out: CodeOutcome = dash.moving || dash.screen !== "code" ? { kind: "none" } : dash.code().act(input, now());
        if (out.kind === "moved") { sound.cue("move"); showConfirmRows(); }
        // A on NO is B [design] (CREATE ACCOUNT?'s inputs table); on SIGN-IN
        // CODE either button is A.
        else if (out.kind === "answer") sound.cue(out.button === 0 || dash.code().state === "code" ? "select" : "back");
        else if (out.kind === "back") sound.cue("back");
        return out;
      },
      toLive: () => {
        setOnCode(false);
        if (dash.screen !== "account") { sound.cue("fly"); dash.goTo("account"); }
      },
      toList: (key, f) => {
        setOnCode(false);
        landed = f ?? null;
        if (dash.screen !== "accounts") { sound.cue("fly"); dash.goTo("accounts", key); }
        else if (!dash.moving) { landed = null; f?.(); }
        showRows();
      },
      keyboard: (k, f) => { finished = f; kbInput.open(k); },
      showFields: (values, row, raw) => { dash.accounts().showFields(now(), values, row); showRows(); setRaw(raw); },
      setFields: (values, row, raw) => {
        dash.accounts().setFields(values, row);
        showRows();
        setRaw(raw);
        if (onFieldList()) focusRow(row);
      },
      fieldRow: () => dash.accounts().fields.selected,
      // The page's last input (input.ts): a pad's A opens the keyboard.
      typeIn: (row) => inputMode() !== "gamepad" && inlineOn() && focusRow(row),
      showList: (key) => { dash.accounts().showList(now(), key); showRows(); },
      wait: (on) => { const l = dash.layers.get("wait")!; if (on) l.show(now()); else l.hide(now()); },
      tell: (text, f, ok) => { closed = () => f(); if (!ok) sound.cue("error"); dash.message.tell(text, now()); },
      ask: (text, d, f) => { closed = (a) => f(a === "yes" ? "yes" : "no"); dash.message.ask(text, d, now()); },
      press: () => { dash.press(); sound.cue("select"); },
      notify: (kind) => sound.cue(kind),
      live: (input) => {
        if (input !== "pageUp" && input !== "pageDown" && toMessage(input)) return { kind: "moved" };
        const v = props.live;
        if (dash.moving || dash.screen !== "account" || !v) return { kind: "none" };
        const L = dash.account();
        switch (input) {
          case "up": case "down": {
            if (input === "up" ? L.up() : L.down()) { liveMoved = true; sound.cue("move"); liveText(); return { kind: "moved" }; }
            if (v.scroll && scrollText(input === "up" ? -1 : 1)) { sound.cue("move"); return { kind: "moved" }; }
            return { kind: "none" };
          }
          case "pageUp": case "pageDown":
            if (v.scroll && scrollText(input === "pageUp" ? -4 : 4)) { sound.cue("move"); return { kind: "moved" }; }
            return { kind: "none" };
          case "select": sound.cue("select"); return { kind: "pick", index: L.selected, key: liveKeys[L.selected] };
          case "back": sound.cue("back"); return { kind: "back" };
        }
      },
      games: (input) => {
        const out: GamesOutcome = dash.moving || dash.screen !== "games" ? { kind: "none" } : dash.games().act(input, performance.now() / 1000);
        if (out.kind === "moved") sound.cue("move");
        else if (out.kind === "pick") sound.cue("select");
        else if (out.kind === "back") sound.cue("back");
        return out;
      },
      accounts: (input) => {
        if (toMessage(input)) return { kind: "moved" };
        const out: AccountsOutcome = dash.moving || dash.screen !== "accounts" ? { kind: "none" } : dash.accounts().act(input, performance.now() / 1000);
        if (out.kind === "moved") sound.cue("move");
        else if (out.kind === "pick" || out.kind === "field" || out.kind === "continue") sound.cue("select");
        else if (out.kind === "back") sound.cue("back");
        if (out.kind === "moved") showRows();
        // Typing in place: the focus follows the highlight up and down the field list.
        if (out.kind === "moved" && dash.accounts().state === "fields" && onFieldList()) focusRow(dash.accounts().fields.selected);
        return out;
      },
    });

    const fit = () => dash.resize(canvas.clientWidth || innerWidth, canvas.clientHeight || innerHeight);
    fit();
    const watch = new ResizeObserver(fit);
    watch.observe(canvas);

    // The first frame now, not on the next animation frame: a transition
    // out of the room (RoomDoor.tsx, `outOfTheRoom`) holds the page's
    // rendering, animation frames and all, until it is drawn.
    dash.render(performance.now() / 1000);
    dashShown();

    let raf = 0;
    const frame = (t: number) => {
      // The highlight is the page's pick: one the replica refused (while a
      // layer owned the input, or during the attract) is taken now.
      if (dash.selected !== props.selected) dash.select(props.selected);
      dash.render(t / 1000);
      // The page's buttons follow the bars.
      dash.bars().forEach((b, i) => {
        const el = hits[i];
        if (!el) return;
        el.style.left = `${b.x0 * 100}%`;
        el.style.top = `${b.y0 * 100}%`;
        el.style.width = `${(b.x1 - b.x0) * 100}%`;
        el.style.height = `${(b.y1 - b.y0) * 100}%`;
      });
      // The List's buttons follow its bars and arrows; hidden while the camera moves.
      const onList = dash.screen === "accounts" && !dash.moving;
      const targets = onList ? dash.accounts().targets() : [];
      const follow = (el: HTMLElement | undefined, key: string) => {
        if (!el) return;
        const t = targets.find((q) => q.key === key);
        el.style.display = t ? "" : "none";
        if (!t) return;
        const b = dash.boxOf(t.meshes);
        el.style.left = `${b.x0 * 100}%`;
        el.style.top = `${b.y0 * 100}%`;
        el.style.width = `${(b.x1 - b.x0) * 100}%`;
        el.style.height = `${(b.y1 - b.y0) * 100}%`;
      };
      rowHits.forEach((el, b) => follow(el, `bar:${b}`));
      // The inputs typed in place follow the value bars.
      if (inlineOn()) (props.fieldInputs ?? []).forEach((f, i) => {
        const t = targets.find((q) => q.key === `value:${i}`);
        kbInput.place(f.name, t ? dash.boxOf(t.meshes) : null);
      });
      // CREATE ACCOUNT?'s buttons follow YES and NO.
      const onCodeLevel = dash.screen === "code" && !dash.moving;
      const codeTargets = onCodeLevel ? dash.code().targets() : [];
      confirmHits.forEach((el, i) => {
        const t = codeTargets.find((q) => q.key === `button:${i}`);
        el.style.display = t ? "" : "none";
        if (!t) return;
        const b = dash.boxOf(t.meshes);
        el.style.left = `${b.x0 * 100}%`;
        el.style.top = `${b.y0 * 100}%`;
        el.style.width = `${(b.x1 - b.x0) * 100}%`;
        el.style.height = `${(b.y1 - b.y0) * 100}%`;
      });
      follow(arrowHits.up, "up");
      follow(arrowHits.down, "down");
      // The Live level's buttons follow its bars and arrows.
      const onLiveLevel = dash.screen === "account" && !dash.moving;
      const liveTargets = onLiveLevel ? dash.account().targets() : [];
      const followLive = (el: HTMLElement | undefined, key: string) => {
        if (!el) return;
        const t = liveTargets.find((q) => q.key === key);
        el.style.display = t ? "" : "none";
        if (!t) return;
        const b = dash.boxOf(t.meshes);
        el.style.left = `${b.x0 * 100}%`;
        el.style.top = `${b.y0 * 100}%`;
        el.style.width = `${(b.x1 - b.x0) * 100}%`;
        el.style.height = `${(b.y1 - b.y0) * 100}%`;
      };
      liveHits.forEach((el, b) => followLive(el, `bar:${b}`));
      followLive(liveArrowHits.up, "up");
      followLive(liveArrowHits.down, "down");
      // The pods' buttons follow the pods; hidden while the camera moves.
      const pods = dash.pods();
      for (const k of ["A", "B"] as const) {
        const el = podHits[k];
        if (!el) continue;
        const p = pods.find((q) => q.key === k);
        el.style.display = p ? "" : "none";
        if (!p) continue;
        el.style.left = `${p.box.x0 * 100}%`;
        el.style.top = `${p.box.y0 * 100}%`;
        el.style.width = `${(p.box.x1 - p.box.x0) * 100}%`;
        el.style.height = `${(p.box.y1 - p.box.y0) * 100}%`;
      }
      // The server's line and the message: bottom left, from the orb's left
      // edge to a gap before the A pod, centred on it, sized with the menu
      // (noticePlace.ts). Hidden while the pod is (the camera moving).
      const pa = pods.find((q) => q.key === "A");
      const pic = below.parentElement;
      if (!pa || !pic || !pic.clientHeight) below.style.visibility = "hidden";
      else {
        const o = dash.orb();
        below.style.setProperty("--u", `${noticeUnit(o, pic.clientHeight)}px`);
        const bottom = dash.bars().reduce((m, b) => Math.max(m, b.y1), 0);
        const at = noticePlace(o, pa.box, bottom, below.offsetHeight / pic.clientHeight);
        below.style.left = `${at.left * 100}%`;
        below.style.width = `${at.width * 100}%`;
        below.style.top = `${at.top * 100}%`;
        below.style.visibility = "";
      }
      raf = requestAnimationFrame(frame);
    };
    raf = requestAnimationFrame(frame);
    onCleanup(() => { cancelAnimationFrame(raf); clearTimeout(later); watch.disconnect(); dash.dispose(); x = null; });
  });

  // The new items on the page's pick, by identity (Dashboard.tsx), not the old index.
  createEffect(on(() => props.words.join("\n"), () => { x?.setItems(props.words, undefined, props.selected); }, { defer: true }));
  createEffect(on(() => props.selected, (i) => { if (x && i !== x.selected) sound.cue("move"); x?.select(i); }, { defer: true }));
  createEffect(on(() => props.screen ?? "menu", (s) => { setOnCode(false); if (x && s !== x.screen) sound.cue("fly"); x?.goTo(s, props.accountsRow); showRows(); }, { defer: true }));
  createEffect(() => { const m = props.games; if (m && x) { x.games().setModel(m); showPictures(m); } });
  createEffect(() => { const m = props.accounts; if (m && x) { x.accounts().setModel(m); showEmblems(m); showRows(); } });
  /** The List's rows on its bars now, for the page's buttons; on the field
   * list, one per field ("Gamertag, MasterChief" / "Sign-in code, empty")
   * and Continue. */
  const showRows = () => {
    if (!x) return;
    const a = x.accounts(), rows = a.model.rows;
    setListState(a.state);
    if (a.state === "fields") {
      const f = a.fields;
      const say = (s: string) => s.charAt(0) + s.slice(1).toLowerCase();
      setRowsShown([
        ...f.fields.map((v, i) => ({ label: `${say(v.label)}, ${v.value || "empty"}`, current: f.selected === i })),
        { label: "Continue", current: f.selected === f.fields.length },
      ]);
      return;
    }
    setRowsShown(rows.slice(a.top, a.top + 4).map((r, b) => ({ label: r.meta ? `${r.label}, ${r.meta}` : r.label, current: a.top + b === a.index })));
  };
  // ---- the Live level (FRIENDS, MESSAGES): its view drawn, its text scrolled ----
  let liveId: string | null = null;
  let liveKeys: string[] = [];
  let liveTop = 0;
  let livePocket = "";
  let liveStatus = "";
  /** Whether the highlight was moved in this state (`liveLit`). */
  let liveMoved = false;
  /** The pointer's last place, and its place when the bars were last drawn:
   * a bar drawn anew under a resting pointer gets a pointerenter, which
   * doesn't move the highlight (`pointerMoved`). */
  let pointerAt: { x: number; y: number } | null = null;
  let pointerStill: { x: number; y: number } | null = null;
  /** The view on the level: on a new state the words crossfade and the
   * highlight lands on the view's `lit`; otherwise `liveLit` says. */
  const showLive = (v: LiveView) => {
    if (!x) return;
    const L = x.account();
    const header = props.liveHeader;
    if (header) { L.setGamertag(header.gamertag); L.setDate(header.date); }
    const fresh = v.id !== liveId;
    const sel = liveLit(liveId === null ? null : { id: liveId, keys: liveKeys, selected: L.selected, moved: liveMoved }, v);
    if (fresh) liveMoved = false;
    const apply = () => {
      if (v.pocket !== livePocket) { L.setPocket(v.pocket); livePocket = v.pocket; }
      L.setRows(v.bars.map((b) => ({ word: b.word, mark: b.mark })), sel);
      L.showStatus(!!v.status);
      const lines = v.status ? v.status.join("\n") : "";
      if (v.status && lines !== liveStatus) L.setStatus(v.status);
      liveStatus = lines;
      if (fresh) liveTop = 0;
      liveText();
    };
    liveId = v.id;
    liveKeys = v.bars.map((b) => b.key);
    if (fresh) L.crossfade(performance.now() / 1000, apply); else apply();
  };
  /** The lit bar's words in the message area: cut with "…" on a list, from
   * `liveTop` on a message's own state (owner's decision Q7). */
  const liveText = () => {
    const v = props.live;
    if (!x || !v) return;
    const L = x.account();
    const text = v.detail[L.selected] ?? "";
    const w = L.setMessageWindow(text, v.scroll ? { top: liveTop } : { cut: true });
    liveTop = w.top;
    setLiveSaid(text);
    pointerStill = pointerAt;
    const top = L.top;
    setLiveShown(v.bars.slice(top, top + 4).map((b, i) => ({ label: b.mark ? `${b.word}, ${MARK_SAID[b.mark]}` : b.word, current: top + i === L.selected })));
  };
  /** A message's text a line (or more) up or down; false at its ends. */
  const scrollText = (by: number): boolean => {
    const v = props.live;
    if (!x || !v) return false;
    const L = x.account();
    const was = liveTop;
    liveTop = Math.max(0, liveTop + by);
    const w = L.setMessageWindow(v.detail[L.selected] ?? "", { top: liveTop });
    liveTop = w.top;
    return liveTop !== was;
  };
  createEffect(() => { const v = props.live; if (v && x) showLive(v); });
  const onLive = () => props.screen === "account" && !!props.live && !onCode();
  /** The pointer on a Live bar: the highlight moves to it, without a sound (as the List's). */
  const pointLive = (b: number) => { if (x && !x.moving && x.screen === "account" && x.account().point(b)) { liveMoved = true; liveText(); } };
  onMount(() => {
    const at = (e: PointerEvent) => { pointerAt = { x: e.clientX, y: e.clientY }; };
    window.addEventListener("pointermove", at, { capture: true, passive: true });
    onCleanup(() => window.removeEventListener("pointermove", at, { capture: true }));
  });
  /** An arrow's click or a wheel notch on the Live level: a row up or down, with the beep. */
  const scrollLive = (by: -1 | 1) => { if (x && !x.moving && x.screen === "account" && x.account().scroll(by)) { liveMoved = true; sound.cue("move"); liveText(); } };

  const onList = () => props.screen === "accounts" && !onCode();
  /** The field list's fields typed in place: their inputs lie over the value
   * bars whatever the device, for the mouse and a password manager; which
   * device A came from says whether it types in place or opens the keyboard
   * (`typeIn`). */
  const inlineOn = () => onList() && listState() === "fields" && !!props.fieldInputs?.length;
  /** The values as held into the inputs typed in place. */
  const setRaw = (raw?: readonly string[]) => { if (raw) (props.fieldInputs ?? []).forEach((f, i) => kb?.setValue(f.name, raw[i] ?? "")); };
  /** Whether the focus is on the field list: an input typed in place or a row's button. */
  const onFieldList = () => {
    const a = document.activeElement;
    return !!a && (rowHits.includes(a as HTMLButtonElement) || (a instanceof HTMLInputElement && (props.fieldInputs ?? []).some((f) => f.name === a.name) && !!a.closest("[data-xdash-keyboard]:not([data-open])")));
  };
  /** The focus to row `r` of the field list: a field's input when typing in
   * place, else (and for CONTINUE) its button; false when there is none. */
  const focusRow = (r: number): boolean => {
    const f = props.fieldInputs?.[r];
    if (f && inlineOn() && kb?.focus(f.name)) return true;
    const el = rowHits[r];
    if (!el || el.style.display === "none") return false;
    el.focus({ preventScroll: true });
    return document.activeElement === el;
  };
  /** The code level's two buttons for the pointer and screen readers, and
   * SIGN-IN CODE's code (its digits, or hidden; not the seconds, which
   * would be read each second). */
  const showConfirmRows = () => {
    if (!x) return;
    const c = x.code(), v = c.confirm;
    setConfirmShown(v.buttons.map((b, i) => ({ label: b.charAt(0) + b.slice(1).toLowerCase(), current: v.selected === i })));
    const said = c.state !== "code" ? null : v.value.startsWith("*") ? "Sign-in code hidden" : `Sign-in code ${v.value.replace(/\s+\d+s$/, "")}`;
    setCodeSaid(said);
  };
  /** The pointer on YES or NO: the highlight moves to it, without a sound (by eye). */
  const pointButton = (i: number) => { if (x && !x.moving && x.screen === "code" && x.code().point(i)) showConfirmRows(); };
  /** The pointer on a List bar: the highlight moves to it, without a sound
   * (this project's; retail has no pointer). */
  const pointRow = (b: number) => { if (x && !x.moving && x.accounts().point(b)) showRows(); };
  /** An arrow's click or a wheel notch: a row up or down, with the scroll beep. */
  const scrollRows = (by: -1 | 1) => { if (x && !x.moving && x.screen === "accounts" && x.accounts().scroll(by)) { sound.cue("move"); showRows(); } };
  let wheelSum = 0, wheelAt = 0;
  const onWheel = (e: WheelEvent) => {
    if (!onList() && !onLive()) return;
    e.preventDefault();
    const t = performance.now();
    if (t - wheelAt > 400) wheelSum = 0;
    wheelSum += e.deltaY;
    if (Math.abs(wheelSum) < 40 || t - wheelAt < 120) return;
    if (onLive()) scrollLive(wheelSum > 0 ? 1 : -1);
    else scrollRows(wheelSum > 0 ? 1 : -1);
    wheelSum = 0;
    wheelAt = t;
  };
  const onMenu = () => (props.screen ?? "menu") === "menu";
  // The Games screen's pictures (the disc's tile, saves' and maps' pictures):
  // each URL loaded once and kept, then handed to the screen by its key.
  const textures = new Map<string, Promise<THREE.Texture | null>>();
  const loadPicture = (url: string, crop?: Crop) => {
    const id = crop ? `${url}#${crop.join(",")}` : url;
    let p = textures.get(id);
    if (!p) {
      p = new THREE.TextureLoader().loadAsync(url).then((t) => {
        t.colorSpace = THREE.SRGBColorSpace;
        if (!crop) return t;
        // Only the cropped part, on a canvas of its own (the icon's shader
        // reads its picture whole).
        const img = t.image as HTMLImageElement;
        const [x, y, w, h] = crop;
        const sw = img.width * w, sh = img.height * h, size = Math.round(Math.min(512, Math.max(sw, sh)));
        const c = document.createElement("canvas");
        c.width = c.height = size;
        c.getContext("2d")!.drawImage(img, img.width * x, img.height * y, sw, sh, 0, 0, size, size);
        t.dispose();
        const out = new THREE.CanvasTexture(c);
        out.colorSpace = THREE.SRGBColorSpace;
        return out;
      }, () => null);
      textures.set(id, p);
    }
    return p;
  };
  const shown = new Map<string, string | null>();
  const showPictures = (m: GamesModel) => {
    const want: [string, string | null, Crop?][] = [[DISC, m.disc.picture ?? null, m.disc.crop]];
    for (const it of m.disc.items ?? []) want.push([`${DISC}/${it.key}`, it.picture ?? null]);
    for (const l of m.lists) {
      want.push([l.key, l.picture ?? null, l.crop]);
      for (const it of l.items) want.push([`${l.key}/${it.key}`, it.picture ?? null]);
    }
    for (const [key, url, crop] of want) {
      if (shown.get(key) === url) continue;
      shown.set(key, url);
      if (!url) { x?.games().picture(key, null); continue; }
      void loadPicture(url, crop).then((t) => { if (shown.get(key) === url) x?.games().picture(key, t); });
    }
  };
  onCleanup(() => { for (const p of textures.values()) void p.then((t) => t?.dispose()); });

  // The List's emblems: each account's picture, or the art pack's when the
  // server has none; handed to the List by the row's key.
  const emblems = new Map<string, string | null>();
  const showEmblems = (m: AccountsModel) => {
    for (const r of m.rows) {
      if (r.kind !== "account") continue;
      const url = r.picture ?? r.fallback ?? null;
      if (emblems.get(r.key) === url) continue;
      emblems.set(r.key, url);
      if (!url) { x?.accounts().picture(r.key, null); continue; }
      void loadPicture(url).then(async (t) => t ?? (r.fallback && r.fallback !== url ? await loadPicture(r.fallback) : null))
        .then((t) => { if (emblems.get(r.key) === url) x?.accounts().picture(r.key, t); });
    }
  };

  return (
    <div class="dx-xdash" onWheel={onWheel}>
      {canvas}
      <nav class="dx-xdash-hits" aria-label="Dashboard" style={{ display: onMenu() ? undefined : "none" }}>
        <For each={props.labels}>
          {(label, i) => (
            <button
              ref={(el) => { hits[i()] = el; }}
              class="dx-xdash-hit"
              aria-current={props.selected === i() ? "true" : undefined}
              onFocus={() => props.onFocus(i())}
              onClick={() => props.onPick(i())}
            >
              <span class="dx-xdash-label">{label}</span>
            </button>
          )}
        </For>
      </nav>
      <nav class="dx-xdash-hits" aria-label={listState() === "fields" ? "Sign in with a code" : "Sign in"} style={{ display: onList() ? undefined : "none" }}>
        <For each={rowsShown()}>
          {(r, b) => (
            <button
              ref={(el) => { rowHits[b()] = el; }}
              class="dx-xdash-hit"
              aria-current={r.current ? "true" : undefined}
              onPointerEnter={() => pointRow(b())}
              onFocus={() => pointRow(b())}
              onClick={() => { pointRow(b()); props.onAccountPick?.(); }}
            >
              <span class="dx-xdash-label">{r.label}</span>
            </button>
          )}
        </For>
        <For each={["up", "down"] as const}>
          {(k) => (
            <button ref={(el) => { arrowHits[k] = el; }} class="dx-xdash-hit" tabIndex={-1} style={{ display: "none" }} onClick={() => scrollRows(k === "up" ? -1 : 1)}>
              <span class="dx-xdash-label">{k === "up" ? "Scroll up" : "Scroll down"}</span>
            </button>
          )}
        </For>
      </nav>
      <nav class="dx-xdash-hits" aria-label={codeSaid() === null ? "Create account?" : "Sign-in code"} style={{ display: onCode() ? undefined : "none" }}>
        <output class="dx-xdash-label" aria-live="polite">{onCode() ? codeSaid() ?? "" : ""}</output>
        <For each={confirmShown()}>
          {(r, i) => (
            <button
              ref={(el) => { confirmHits[i()] = el; }}
              class="dx-xdash-hit"
              aria-current={r.current ? "true" : undefined}
              onPointerEnter={() => pointButton(i())}
              onFocus={() => pointButton(i())}
              onClick={() => { pointButton(i()); props.onAccountPick?.(); }}
            >
              <span class="dx-xdash-label">{r.label}</span>
            </button>
          )}
        </For>
      </nav>
      <nav class="dx-xdash-hits" aria-label={props.live?.pocket === "MESSAGES" ? "Messages" : props.live?.pocket === "LIVE" ? "Account" : "Friends"} style={{ display: onLive() ? undefined : "none" }}>
        <For each={liveShown()}>
          {(r, b) => (
            <button
              ref={(el) => { liveHits[b()] = el; }}
              class="dx-xdash-hit"
              aria-current={r.current ? "true" : undefined}
              onPointerEnter={(e) => { if (pointerMoved(pointerStill, e.clientX, e.clientY)) pointLive(b()); }}
              onFocus={() => pointLive(b())}
              onClick={() => { pointLive(b()); props.onLivePick?.(); }}
            >
              <span class="dx-xdash-label">{r.label}</span>
            </button>
          )}
        </For>
        <For each={["up", "down"] as const}>
          {(k) => (
            <button ref={(el) => { liveArrowHits[k] = el; }} class="dx-xdash-hit" tabIndex={-1} style={{ display: "none" }} onClick={() => scrollLive(k === "up" ? -1 : 1)}>
              <span class="dx-xdash-label">{k === "up" ? "Scroll up" : "Scroll down"}</span>
            </button>
          )}
        </For>
        <output class="dx-xdash-label" aria-live="polite">{onLive() ? liveSaid() : ""}</output>
      </nav>
      <For each={["A", "B"] as const}>
        {(k) => (
          <button
            ref={(el) => { podHits[k] = el; }}
            class="dx-xdash-hit dx-xdash-pod"
            tabIndex={-1}
            style={{ display: "none" }}
            onPointerEnter={() => x?.hoverPod(k)}
            onPointerLeave={() => x?.hoverPod(null)}
            onClick={() => props.onPod?.(k)}
          >
            <span class="dx-xdash-label">{k === "A" ? "select" : "back"}</span>
          </button>
        )}
      </For>
      <div ref={overlay} class="dx-xdash-overlay" />
      <div ref={below} class="dx-xdash-below" style={{ display: onMenu() ? undefined : "none" }}>{props.children}</div>
    </div>
  );
}
