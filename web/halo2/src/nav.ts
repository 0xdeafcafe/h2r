// One list moved through with the keyboard or a pad: up and down move,
// A (Enter, Space) picks, B (Escape, Backspace) goes back. The screen that
// is showing owns the input; it calls `listNav` and gets the selection.

import { createSignal, onCleanup, type Accessor } from "solid-js";

export interface ListNav {
  sel: Accessor<number>;
  setSel(i: number): void;
}

export interface NavItem { disabled?: boolean }

/** The next selectable index from `from`, `by` steps (wrapping), or `from`. */
export function step(items: readonly NavItem[], from: number, by: 1 | -1): number {
  const n = items.length;
  for (let k = 1; k <= n; k++) {
    const i = (((from + by * k) % n) + n) % n;
    if (!items[i]?.disabled) return i;
  }
  return from;
}

export function listNav(opts: {
  items: () => readonly NavItem[];
  pick: (i: number) => void;
  back?: () => void;
  /** Ignore input while this is true (a file dialog or a busy screen). */
  paused?: () => boolean;
  /** The title screen also accepts the controller Start button. */
  startSelects?: () => boolean;
  /** While this gives something (the room), the keys and the pad move and
   * pick through it rather than the list. */
  steer?: () => { move(by: 1 | -1): void; act(): void } | null;
}): ListNav {
  const first = () => Math.max(0, opts.items().findIndex((x) => !x.disabled));
  const [sel, setSel] = createSignal(first());
  const move = (by: 1 | -1) => {
    const steer = opts.steer?.();
    if (steer) steer.move(by); else setSel(step(opts.items(), sel(), by));
  };
  const act = () => {
    const steer = opts.steer?.();
    if (steer) steer.act(); else if (!opts.items()[sel()]?.disabled) opts.pick(sel());
  };

  const onKey = (e: KeyboardEvent) => {
    if (opts.paused?.() || (e.target instanceof HTMLInputElement && e.key !== "Escape")) return;
    const across = !!opts.steer?.();
    if (e.key === "ArrowDown" || e.key === "s" || (across && (e.key === "ArrowRight" || e.key === "d"))) move(1);
    else if (e.key === "ArrowUp" || e.key === "w" || (across && (e.key === "ArrowLeft" || e.key === "a"))) move(-1);
    else if (e.key === "Enter" || e.key === " ") act();
    else if ((e.key === "Escape" || e.key === "Backspace") && opts.back) opts.back();
    else return;
    e.preventDefault();
  };
  window.addEventListener("keydown", onKey);

  // Pads: d-pad or left stick with repeat, A picks, B goes back.
  let raf = 0;
  let held = { up: 0, down: 0, a: false, b: false };
  const frame = (t: number) => {
    raf = requestAnimationFrame(frame);
    const pad = navigator.getGamepads?.().find((p) => p);
    if (!pad) return;
    const a = !!pad.buttons[0]?.pressed || (!!opts.startSelects?.() && !!pad.buttons[9]?.pressed);
    const b = !!pad.buttons[1]?.pressed;
    // A press made while paused (skipping the intro) is not one when the pause ends.
    if (opts.paused?.()) { held = { up: 0, down: 0, a, b }; return; }
    const across = !!opts.steer?.();
    const y = pad.axes[1] ?? 0, x = across ? pad.axes[0] ?? 0 : 0;
    const down = !!pad.buttons[13]?.pressed || y > 0.6 || x > 0.6 || (across && !!pad.buttons[15]?.pressed);
    const up = !!pad.buttons[12]?.pressed || y < -0.6 || x < -0.6 || (across && !!pad.buttons[14]?.pressed);
    const repeat = (dir: "up" | "down", on: boolean, by: 1 | -1) => {
      if (!on) { held[dir] = 0; return; }
      if (held[dir] === 0 || t - held[dir] > 180) { move(by); held[dir] = held[dir] === 0 ? t + 220 : t; }
    };
    repeat("down", down, 1);
    repeat("up", up, -1);
    if (a && !held.a) act();
    if (b && !held.b) opts.back?.();
    held = { ...held, a, b };
  };
  raf = requestAnimationFrame(frame);

  onCleanup(() => { window.removeEventListener("keydown", onKey); cancelAnimationFrame(raf); });
  return { sel, setSel };
}
