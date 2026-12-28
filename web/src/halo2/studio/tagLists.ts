// What tags each map of the open disc holds, and which of them each names, for
// Studio's list of every level's tags (docs/apps/studio-web/web-editor.md,
// "Every map's tags at once"). A map's list is read once and kept in this
// browser under the map's own key (fromDisc.ts), so another visit, or another
// disc with the same map, has it already.
//
// The maps are read in a worker of their own, one at a time: the disc's worker
// answers Studio meanwhile, and a stop keeps the lists there are.

import type { DiscFile, TagsListed } from "../protocol";
import { SideWorker } from "../side";
import { ids, keep, kept } from "./fromDisc";
import type { HostEvent } from "./model";

/** One map of the disc, or a level converted from another game: its file, which
 * is made when it is asked for, and what its list is kept under. */
export interface ListedMap {
  name: string;
  file(): Promise<DiscFile>;
  key(): Promise<string>;
}

let running: AbortController | null = null;

/** Ends the reading that runs. It says nothing more, and keeps the lists of
 * the maps it was through with. */
export function stopLists() {
  running?.abort();
  running = null;
}

const says = (e: unknown) => (e as Error | null)?.message ?? String(e);

/** Hands Studio the list of every one of `maps`. Without `go`, only when all of
 * them are kept already. The last event says how many are missing. */
export async function tagLists(maps: ListedMap[], go: boolean, push: (e: HostEvent) => void): Promise<void> {
  stopLists();
  const stop = new AbortController();
  running = stop;
  const here = () => !stop.signal.aborted;
  const of = maps.length;
  const failed: string[] = [];

  const found: { name: string; file: ListedMap["file"]; key: string }[] = [];
  const have = await ids("tags").catch(() => new Set<string>());
  for (const { name, file, key } of maps) {
    try {
      found.push({ name, file, key: await key() });
    } catch (e) {
      failed.push(`${name}: ${says(e)}`);
    }
    if (!here()) return;
  }
  const missing = found.filter((m) => !have.has(m.key)).length;
  if (missing > 0 && !go) {
    running = null;
    return push({ kind: "lists", missing, of, failed: [] });
  }

  let side: SideWorker | null = null;
  let unkept: string | undefined;
  stop.signal.addEventListener("abort", () => side?.stop());
  try {
    for (const [i, { name, file, key }] of found.entries()) {
      push({ kind: "listing", map: name, done: i, of });
      let bytes = have.has(key) ? await kept("tags", key, key).catch(() => null) : null;
      if (!bytes && here()) {
        try {
          side ??= new SideWorker();
          const read = await side.ask<TagsListed>({ op: "tags.list", file: await file() });
          bytes = new Uint8Array(read.list);
          await keep("tags", key, key, bytes).catch((e) => (unkept = says(e)));
        } catch (e) {
          if (here()) failed.push(`${name}: ${says(e)}`);
        }
      }
      if (!here()) return;
      if (bytes) push({ kind: "listed", map: name, bytes });
    }
    push({ kind: "lists", missing: 0, of, failed, unkept });
  } finally {
    side?.stop();
    if (running === stop) running = null;
  }
}
