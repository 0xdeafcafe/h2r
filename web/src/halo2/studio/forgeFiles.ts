// The Forge maps and prefabs Studio shares with the games of this browser
// (docs/apps/studio-web/web-editor.md, "A Forge map"): one file has them all
// (../forgeKeep.ts), and Studio has each at its path in the data root, as the
// desktop's does. What a game or another tab saves is told to Studio.

import { loadForge, saveForge, type ForgeFiles } from "../forgeKeep";
import type { Store } from "../liftCache";

const DATA = "/data/";
const SHARED = /^(map-variants\/.+\.h2mapvariant|forge\/prefabs\/.+\.h2prefab)$/;

/** The name `path` of Studio's has among the shared files; null for a file that is Studio's alone. */
export function sharedName(path: string): string | null {
  const name = path.startsWith(DATA) ? path.slice(DATA.length) : "";
  return SHARED.test(name) ? name : null;
}

/** Studio's side of them. */
export class ForgeFilesOf {
  /** The files as Studio has them. */
  private known: ForgeFiles = {};
  private last: Promise<unknown> = Promise.resolve();

  /** `tell` gives Studio the file at a path of its own, null for one that is gone. */
  constructor(private readonly store: () => Promise<Store | null>, private readonly tell: (path: string, text: string | null) => void) {}

  private turn<T>(job: () => Promise<T>): Promise<T> {
    const done = this.last.then(job);
    this.last = done.catch(() => {});
    return done;
  }

  private heard(now: ForgeFiles) {
    const before = this.known;
    this.known = now;
    for (const [name, text] of Object.entries(now)) if (before[name] !== text) this.tell(DATA + name, text);
    for (const name of Object.keys(before)) if (!(name in now)) this.tell(DATA + name, null);
  }

  /** Tells Studio what is new in the file since it last had it. */
  look(): Promise<void> {
    return this.turn(async () => this.heard(await loadForge(await this.store())));
  }

  /** Keeps what Studio wrote as `name`, or drops it (null). What others keep stays. */
  keep(name: string, text: string | null): Promise<void> {
    return this.turn(async () => {
      const store = await this.store();
      if (!store) throw new Error("This browser keeps no files for the page. Export the Forge map before you close it");
      const after = { ...this.known };
      if (text === null) delete after[name];
      else after[name] = text;
      const now = await saveForge(store, this.known, after);
      this.known = after;
      this.heard(now);
    });
  }
}
