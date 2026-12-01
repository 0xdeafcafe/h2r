// What the game keeps in the visitor's browser between visits
// (docs/runtime/web-runtime/web-runtime.md, "Kept between visits"): the
// hard disk's saves and profiles, per disc, and the game's settings file.
// The game worker (gameWorker.ts) hands both to the runtime at boot
// (`h2rt_init`'s saves, `h2rt_settings_load`) and offers each new copy the
// runtime hands back after a step (`h2rt_saves`, `h2rt_settings`). A copy
// is written once per `delay` at most, the newest one, and at once when the
// page hides. They live in the origin private file system beside the lifted
// module (liftCache.ts, whose entries are named apart) and never leave the
// visitor's browser. A write that fails (quota, a private window) costs
// only that copy: the next change writes again.

import type { Store } from "./liftCache";

/** The settings file: one for every disc, as the native host's `settings.toml`. */
export const SETTINGS = "h2-settings.toml";

/** The hard disk's kept partitions for the disc whose default.xbe hashes to `xbeSha256`. */
export const savesName = (xbeSha256: string) => `h2-saves-${xbeSha256}.bin`;

/** How long a change waits before it is written, at most (ms). */
export const KEEP_EVERY = 2000;

export interface Timers {
  set(f: () => void, ms: number): unknown;
  clear(t: unknown): void;
}

const realTimers: Timers = {
  set: (f, ms) => setTimeout(f, ms),
  clear: (t) => clearTimeout(t as ReturnType<typeof setTimeout>),
};

/** One kept file. */
export interface Keeper {
  /** What an earlier visit kept, or null. */
  load(): Promise<Uint8Array<ArrayBuffer> | null>;
  /** The newest copy: written within `delay`, with whatever is newer by then. */
  offer(bytes: Uint8Array): void;
  /** Writes the copy that waits now (the page hid, the game ended). */
  flush(): Promise<void>;
}

export function keeper(store: Store | null, name: string, delay = KEEP_EVERY, timers: Timers = realTimers): Keeper {
  let waiting: Uint8Array | null = null;
  let timer: unknown = null;
  let chain: Promise<void> = Promise.resolve();
  const flush = () => {
    if (timer !== null) {
      timers.clear(timer);
      timer = null;
    }
    const bytes = waiting;
    waiting = null;
    if (bytes && store) chain = chain.then(() => store.put(name, bytes)).catch(() => {});
    return chain;
  };
  return {
    async load() {
      if (!store) return null;
      return store.get(name).catch(() => null);
    },
    offer(bytes) {
      waiting = bytes;
      // A write already waits: it takes this copy. Changes that keep coming
      // are still written every `delay`.
      if (timer === null) timer = timers.set(() => { timer = null; void flush(); }, delay);
    },
    flush,
  };
}

const hex = (b: ArrayBuffer) => [...new Uint8Array(b)].map((x) => x.toString(16).padStart(2, "0")).join("");

/** The disc's saves and the settings, kept in `store`. */
export interface Kept {
  saves: Keeper;
  settings: Keeper;
  flush(): Promise<void>;
}

/** The keepers for the disc whose default.xbe is `xbe`: its saves are named by its SHA-256. */
export async function keeps(store: Store | null, xbe: Uint8Array<ArrayBuffer>, delay = KEEP_EVERY, timers: Timers = realTimers): Promise<Kept> {
  const disc = hex(await crypto.subtle.digest("SHA-256", xbe));
  const saves = keeper(store, savesName(disc), delay, timers);
  const settings = keeper(store, SETTINGS, delay, timers);
  return { saves, settings, flush: () => Promise.all([saves.flush(), settings.flush()]).then(() => {}) };
}
