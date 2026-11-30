// The message overlay's page elements (docs/live/web/xdash/overlays.md, "Overlays";
// the account design's accessibility table): over the canvas, while a
// message is shown, an `alertdialog` labelled by its words, with one unseen
// button over each of OK, YES and NO. Focus moves to the highlighted button
// when the message opens and follows the highlight; it goes back where it
// was when the message closes. Escape is B, the arrows are left and right,
// Enter or Space is A; a click is A on that button and hovering moves the
// highlight. The canvas stays aria-hidden: these are what a screen reader
// and the keyboard reach.

import type { Message, MessageButton, MessageCue, MessageInput } from "../xdash/message";

/** What the dialog needs of a replica: its message, and its projection to
 * place the buttons (a page's own replica, or the room's TV's, dashboard.ts
 * `TvReplica`). */
export interface MessageHost {
  readonly message: Message;
  readonly camera: { readonly aspect: number };
  readonly tall: number;
}

const LABELS: Record<MessageButton, string> = { yes: "Yes", no: "No", ok: "OK" };

/** The keys the dialog takes, as the pad's inputs. */
export const MESSAGE_KEYS: Record<string, MessageInput> = {
  Escape: "back",
  ArrowLeft: "left",
  ArrowRight: "right",
  Enter: "select",
  " ": "select",
};

export interface MessageDialog {
  /** Lay the buttons over the 3D ones again (after a resize). */
  layout(): void;
  dispose(): void;
}

/** Mount the dialog in `host` (positioned, the canvas's size) for `x`'s
 * message. `clock` is the scene's clock; `cue` plays a message's sounds;
 * `answered` hears each answer. */
export function mountMessageDialog(o: {
  host: HTMLElement;
  x: MessageHost;
  clock: () => number;
  cue?: (c: MessageCue) => void;
  answered?: (answer: MessageButton) => void;
}): MessageDialog {
  const { host, x } = o;
  const m = x.message;
  const box = document.createElement("div");
  box.setAttribute("role", "alertdialog");
  box.setAttribute("aria-modal", "true");
  box.hidden = true;
  box.style.cssText = "position:absolute;inset:0;pointer-events:none";
  const words = document.createElement("p");
  words.id = `xdash-message-${Math.random().toString(36).slice(2, 8)}`;
  words.style.cssText = "position:absolute;width:1px;height:1px;overflow:hidden;clip-path:inset(50%)";
  box.setAttribute("aria-labelledby", words.id);
  box.append(words);
  host.append(box);
  let buttons = new Map<MessageButton, HTMLButtonElement>();
  let back: HTMLElement | null = null;
  let shownKind: string | null = null;

  const play = (cues: MessageCue[]) => { for (const c of cues) o.cue?.(c); };
  const input = (i: MessageInput) => {
    const r = m.act(i, o.clock());
    play(r.cues);
    if (r.answer) o.answered?.(r.answer);
  };

  const layout = () => {
    for (const { key, box: b } of m.targets(x.camera.aspect, x.tall)) {
      const el = buttons.get(key);
      if (!el) continue;
      Object.assign(el.style, { left: `${b.x0 * 100}%`, top: `${b.y0 * 100}%`, width: `${(b.x1 - b.x0) * 100}%`, height: `${(b.y1 - b.y0) * 100}%` });
    }
  };

  const sync = () => {
    if (m.kind === null) {
      if (shownKind === null) return;
      shownKind = null;
      box.hidden = true;
      for (const el of buttons.values()) el.remove();
      buttons = new Map();
      // Focus goes back where it was before the message.
      if (back?.isConnected) back.focus();
      back = null;
      return;
    }
    if (shownKind === null) back = document.activeElement as HTMLElement | null;
    words.textContent = m.text;
    if (shownKind !== m.kind) {
      shownKind = m.kind;
      for (const el of buttons.values()) el.remove();
      buttons = new Map();
      const keys: MessageButton[] = m.kind === "ask" ? ["yes", "no"] : m.kind === "tell" ? ["ok"] : [];
      for (const key of keys) {
        const el = document.createElement("button");
        el.type = "button";
        el.textContent = LABELS[key];
        el.dataset.message = key;
        el.style.cssText = "position:absolute;opacity:0;pointer-events:auto;cursor:pointer;border:0;padding:0;background:none";
        el.addEventListener("click", () => {
          play(m.point(key, o.clock()));
          input("select");
        });
        el.addEventListener("pointerenter", () => play(m.point(key, o.clock())));
        box.append(el);
        buttons.set(key, el);
      }
      box.hidden = false;
      layout();
    }
    // Focus follows the highlight; a blocking message holds it on the dialog.
    const sel = m.selected;
    const el = sel ? buttons.get(sel) : null;
    if (el && document.activeElement !== el) el.focus();
    else if (!el) { box.tabIndex = -1; box.focus(); }
  };

  box.addEventListener("keydown", (e) => {
    const i = MESSAGE_KEYS[e.key];
    if (!i) return;
    e.preventDefault();
    e.stopPropagation();
    input(i);
  });
  const prev = m.onChange;
  m.onChange = () => { prev?.(); sync(); };
  addEventListener("resize", layout);
  sync();
  return {
    layout,
    dispose() {
      removeEventListener("resize", layout);
      m.onChange = prev;
      box.remove();
    },
  };
}
