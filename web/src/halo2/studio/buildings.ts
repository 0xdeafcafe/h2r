// The buildings cut out of the visitor's own disc for Studio's Building tool
// (docs/apps/studio-web/web-editor.md, "Buildings"). A level's take minutes
// to cut, so they are kept in this browser's IndexedDB, marked as built from
// the visitor's disc. They are the game's own geometry: they are never sent
// anywhere, and Studio does not put them in what it downloads.
//
// The cut runs in a worker of its own, which ends with it: the disc's worker
// answers Studio meanwhile, and what the cut took in memory is given back.

import type { BuildingsCut, DiscFile, Heard } from "../protocol";
import { SideWorker } from "../side";

const STORE = "levels";

/** The mark on each record. */
const FROM = "built from your disc";

/** One level's buildings as they are kept, under the level's name. `key`
 * names the map they were cut from and the cutter that did it. */
interface Kept {
  key: string;
  from: string;
  bytes: Uint8Array;
}

function db(): Promise<IDBDatabase> {
  return new Promise((ok, err) => {
    // A database of its own, so it can be dropped without the visitor's work.
    const r = indexedDB.open("h2studio-from-your-disc", 1);
    r.onupgradeneeded = () => r.result.createObjectStore(STORE);
    r.onsuccess = () => ok(r.result);
    r.onerror = () => err(r.error);
  });
}

async function kept(level: string, key: string): Promise<Uint8Array | null> {
  if (!("indexedDB" in globalThis)) return null;
  const d = await db();
  try {
    const row = await new Promise<Kept | undefined>((ok, err) => {
      const r = d.transaction(STORE, "readonly").objectStore(STORE).get(level);
      r.onsuccess = () => ok(r.result as Kept | undefined);
      r.onerror = () => err(r.error);
    });
    return row?.key === key ? row.bytes : null;
  } finally {
    d.close();
  }
}

/** Keeps a level's buildings in the place of what was kept of it before. */
async function keep(level: string, key: string, bytes: Uint8Array): Promise<void> {
  const d = await db();
  try {
    await new Promise<void>((ok, err) => {
      const t = d.transaction(STORE, "readwrite");
      t.objectStore(STORE).put({ key, from: FROM, bytes } satisfies Kept, level);
      t.oncomplete = () => ok();
      t.onabort = () => err(t.error);
    });
  } finally {
    d.close();
  }
}

export interface Cut {
  bytes: Uint8Array;
  /** It was kept from an earlier cut. */
  kept: boolean;
  /** Why it could not be kept for the next time. */
  unkept?: string;
}

let running: SideWorker | null = null;

/** The buildings of `level`: as they were kept, or cut out of `files`, whose
 * first is its map. */
export async function buildings(level: string, files: DiscFile[], heard: (at: Heard) => void): Promise<Cut> {
  stopCut();
  const side = new SideWorker();
  running = side;
  try {
    const key = await side.ask<string>({ op: "buildings.key", files, level });
    const had = await kept(level, key).catch(() => null);
    if (had) return { bytes: had, kept: true };
    const cut = await side.ask<BuildingsCut>({ op: "buildings.cut", files, level }, heard);
    const bytes = new Uint8Array(cut.stock);
    try {
      await keep(level, key, bytes);
    } catch (e) {
      return { bytes, kept: false, unkept: (e as Error | null)?.message ?? "there is no room" };
    }
    return { bytes, kept: false };
  } finally {
    side.stop();
    if (running === side) running = null;
  }
}

/** Ends the cut that runs: what it had is gone. */
export function stopCut() {
  running?.stop();
  running = null;
}
