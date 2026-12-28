// What every map of the open disc can place, for Studio's palettes and its
// brush (docs/apps/studio-web/web-editor.md, "What every map has"). A map's
// part is read once and kept in this browser under the map's own key
// (fromDisc.ts), so a read that was stopped goes on with the maps it had, and
// another visit has them all. It is what the visitor's disc says of its own
// tags: it is never sent anywhere.
//
// The maps are read one at a time, each in a worker that ends with it: a level
// and its geometry fill a good part of what one may hold.

import type { DiscFile, PalettesJoined } from "../protocol";
import { SideWorker } from "../side";
import { ids, keep, kept } from "./fromDisc";
import { asFile } from "./madeMaps";
import type { HostEvent } from "./model";

/** One map of the disc: its name without `.map`, its files with it first, and
 * what its part is kept under. */
export interface PaletteMap {
  name: string;
  files(): DiscFile[];
  key(): Promise<string>;
}

let running: AbortController | null = null;

/** Ends the read that runs. It says nothing more, and what it kept stays. */
export function stopPalettes() {
  running?.abort();
  running = null;
}

const says = (e: unknown) => (e as Error | null)?.message ?? String(e);

/** Hands Studio the catalogue of `maps`. Without `go`, only when every part of
 * it is kept already, and nothing is said when one is not. `again` reads the
 * maps though their parts are kept. */
export async function palettes(maps: PaletteMap[], how: { go: boolean; again?: boolean }, push: (e: HostEvent) => void): Promise<void> {
  stopPalettes();
  const stop = new AbortController();
  running = stop;
  const here = () => !stop.signal.aborted;
  const of = maps.length;
  const failed: string[] = [];
  let side: SideWorker | null = null;
  stop.signal.addEventListener("abort", () => side?.stop());
  try {
    if (!of) throw new Error("No disc is open.");
    const keys = [];
    for (const map of maps) {
      keys.push(await map.key().catch((e) => { failed.push(`${map.name}: ${says(e)}`); return null; }));
      if (!here()) return;
    }
    const have = how.again ? new Set<string>() : await ids("palettes").catch(() => new Set<string>());
    if (!how.go && keys.some((key) => key === null || !have.has(key))) return;

    let unkept: string | undefined;
    const parts: DiscFile[] = [];
    for (const [i, map] of maps.entries()) {
      const key = keys[i];
      if (!key) continue;
      push({ kind: "palettesReading", map: map.name, done: i, of });
      let part = have.has(key) ? await kept("palettes", key, key).catch(() => null) : null;
      if (!part && here()) {
        side = new SideWorker();
        try {
          part = new Uint8Array(await side.ask<ArrayBuffer>({ op: "palettes.part", files: map.files(), level: map.name }));
          await keep("palettes", key, key, part).catch((e) => (unkept = says(e)));
        } catch (e) {
          if (here()) failed.push(`${map.name}: ${says(e)}`);
        } finally {
          side.stop();
        }
      }
      if (!here()) return;
      // The number keeps them in the disc's order.
      if (part) parts.push(asFile(`${String(i).padStart(3, "0")}-${map.name}`, part as BlobPart));
    }
    if (!parts.length) throw new Error(failed.join("; "));
    side = new SideWorker();
    const got = await side.ask<PalettesJoined>({ op: "palettes.join", parts });
    if (here()) push({ kind: "palettes", catalogue: new Uint8Array(got.catalogue), problems: [...failed, ...got.problems], unkept });
  } catch (e) {
    if (here()) push({ kind: "palettes", why: says(e) });
  } finally {
    side?.stop();
    if (running === stop) running = null;
  }
}
