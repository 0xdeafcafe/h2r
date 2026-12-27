// The buildings cut out of the visitor's own disc for Studio's Building tool
// (docs/apps/studio-web/web-editor.md, "Buildings"). A level's take minutes
// to cut, so they are kept in this browser (fromDisc.ts), under the level's
// name and marked as built from the visitor's disc. They are the game's own
// geometry: they are never sent anywhere, and Studio does not put them in what
// it downloads.
//
// The cut runs in a worker of its own, which ends with it: the disc's worker
// answers Studio meanwhile, and what the cut took in memory is given back.

import type { BuildingsCut, DiscFile, Heard } from "../protocol";
import { SideWorker } from "../side";
import { keep, kept } from "./fromDisc";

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
    const had = await kept("levels", level, key).catch(() => null);
    if (had) return { bytes: had, kept: true };
    const cut = await side.ask<BuildingsCut>({ op: "buildings.cut", files, level }, heard);
    const bytes = new Uint8Array(cut.stock);
    try {
      await keep("levels", level, key, bytes);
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
