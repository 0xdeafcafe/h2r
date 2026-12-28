// The search of every level's values for Studio
// (docs/apps/studio-web/web-editor.md, "Every level's values"). A worker opens
// one map of the disc after another and looks through its tags; what it finds
// is handed over as each map is done, so the list grows while the rest are
// read. Nothing is kept: the next words are looked for again.

import type { DiscFile, ValuesFound } from "../protocol";
import { SideWorker } from "../side";
import type { HostEvent } from "./model";

/** A map to look through: the name Studio has for it, and its file. Of the
 * level that is open only the `structures`: Studio has the rest, as it is
 * changed. */
export interface ValuesMap { name: string; structures?: boolean; file(): Promise<DiscFile> }

/** What is looked for (crates/apps/h2-web/src/values.rs, `Ask`); `room` is how
 * many are taken of all the maps. */
export interface ValuesAsk { query: string; any: boolean; room: number }

let running: AbortController | null = null;

/** Ends the search that runs. It says nothing more. */
export function stopValues() {
  running?.abort();
  running = null;
}

const says = (e: unknown) => (e as Error | null)?.message ?? String(e);

/** Hands Studio what is found in `maps`, one map at a time, and says when there
 * is no more. `reader` starts the worker that reads them. */
export async function findValues(maps: ValuesMap[], ask: ValuesAsk, push: (e: HostEvent) => void, reader: () => Pick<SideWorker, "ask" | "stop"> = () => new SideWorker()): Promise<void> {
  stopValues();
  const stop = new AbortController();
  running = stop;
  const here = () => !stop.signal.aborted;
  let side = reader();
  stop.signal.addEventListener("abort", () => side.stop());
  let room = ask.room;
  try {
    for (const [done, map] of maps.entries()) {
      push({ kind: "valuesReading", map: map.name, done, of: maps.length });
      let got: ValuesFound;
      try {
        got = await side.ask<ValuesFound>({ op: "values.find", file: await map.file(), ask: JSON.stringify({ ...ask, map: map.name, structures: map.structures ?? false, room }) });
      } catch (e) {
        got = { hits: [], truncated: false, problems: [`${map.name}: ${says(e)}`] };
        // One map too large ends its worker, and not the search.
        side.stop();
        if (here()) side = reader();
      }
      if (!here()) return;
      room -= got.hits.length;
      // A map that filled the last of the room may have more.
      const truncated = got.truncated || (room <= 0 && done + 1 < maps.length);
      push({ kind: "valuesFound", map: map.name, found: JSON.stringify({ ...got, truncated }) });
      if (truncated) break;
    }
    push({ kind: "valuesDone" });
  } finally {
    side.stop();
    if (running === stop) running = null;
  }
}
