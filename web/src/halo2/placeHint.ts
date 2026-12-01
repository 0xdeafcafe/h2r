// The hint on how to change place while the game plays: in the game, or
// watching it on the TV from its glass or the couch (Home.tsx `switchView`,
// `watchWheel`; docs/apps/h2-web/web-room-tv.md, "The hint").
// One line, until the visitor has changed place once; then only when they
// seem stuck, at most `HINT.reshows` more times. All of it is kept in this
// browser alone (localStorage), nothing is sent. Pure but for the store, so
// test/halo2/placeHint.test.ts covers it.

import type { Device } from "./pageInput";

export const HINT = {
  /** Seconds the hint stays before it fades [by-eye]. */
  show: 8,
  /** Inputs that did nothing within `within` seconds that bring it back [by-eye]. */
  stuck: 3,
  within: 6,
  /** How many more times it may come back after the visitor has learned it [the owner's: one or two]. */
  reshows: 2,
} as const;

/** Where the visitor is while the game plays. */
export type Place = "game" | "tv" | "couch";

/** The hint's words for a place and the device last used (`ps`: a PlayStation pad). */
export function hintText(place: Place, device: Device, ps: boolean): string {
  const key = device === "pad" ? (ps ? "the touchpad" : "the Xbox button") : "`";
  if (place === "game") return `Press ${key} to step out and watch on the TV`;
  if (device === "pad") return `Press ${key} to play again`;
  const scroll = place === "tv" ? "Scroll back to sit on the couch" : "Scroll in to go to the TV";
  return device === "touch" ? `Press ${key} to play again` : `${scroll} · ${key} to play again`;
}

export interface HintStore {
  getItem(key: string): string | null;
  setItem(key: string, value: string): void;
}

const KEY = "h2r.placeHint";

/** The hint's memory: whether the visitor has changed place, how often it has come back, and the inputs that did nothing lately. */
export function createPlaceHint(store: HintStore | null) {
  let saved = { learned: false, reshown: 0 };
  try {
    const s = store?.getItem(KEY);
    if (s) saved = { ...saved, ...JSON.parse(s) };
  } catch { /* a store we can't read: start fresh */ }
  const save = () => { try { store?.setItem(KEY, JSON.stringify(saved)); } catch { /* full or blocked */ } };
  let dead: number[] = [];
  return {
    /** Show it when the game first takes the window: not once learned. */
    get wanted() { return !saved.learned; },
    /** The visitor changed place: learned. */
    switched() {
      dead = [];
      if (!saved.learned) { saved.learned = true; save(); }
    },
    /** An input that did nothing at `now` (seconds). True when the hint
     * should come back: enough of them close together, and comebacks left. */
    nothing(now: number): boolean {
      dead = [...dead.filter((t) => now - t < HINT.within), now];
      if (dead.length < HINT.stuck) return false;
      dead = [];
      if (!saved.learned) return true;
      if (saved.reshown >= HINT.reshows) return false;
      saved.reshown++;
      save();
      return true;
    },
  };
}
