// The open level for Halo 2 on the original Xbox
// (docs/apps/studio/xbox-export.md, "In the browser"), made in a worker of its
// own (crates/apps/h2-web/src/xbox.rs): the whole level is in memory there,
// some four times over, and the worker gives it back when it ends. The file is
// here until the visitor has it or closes the window, and goes nowhere but into
// their downloads.

import type { DiscFile, Heard, XboxMade } from "../protocol";
import { SideWorker } from "../side";
import { asFile, filesOf, type Named, type Package } from "./madeMaps";

/** Said of a job that the browser ended for want of memory. */
export const NO_ROOM = "the browser ran out of memory. Close other tabs or use a computer with more, or export it with h2studio";

let running: SideWorker | null = null;
let made: Blob | null = null;

/** Why a job ended early, in words. A module that gets no more memory stops
 * where it is, which each browser says its own way. */
export function why(e: unknown): string {
  const said = (e as Error | null)?.message ?? String(e);
  return e instanceof RangeError || /unreachable|out of memory|allocation failed|memory access|ended early/i.test(said) ? NO_ROOM : said;
}

/** Does `ask` (crates/apps/h2-web/src/xbox.rs, `Ask`) over `disc`, every map of
 * the open disc by its file name in small letters, with the `files` of what
 * goes in and the package `own` of a level that was built here. */
export async function makeXbox(ask: unknown, disc: readonly DiscFile[], own: Package | null, files: readonly Named[], heard: (at: Heard) => void): Promise<Omit<XboxMade, "file">> {
  stopXbox();
  const side = new SideWorker();
  running = side;
  try {
    const all = [...disc, ...(own ? await filesOf(own) : []), ...files.map((f) => asFile(f.path, f.bytes.slice()))];
    const { file, ...rest } = await side.ask<XboxMade>({ op: "xbox.make", files: all, ask: JSON.stringify(ask) }, heard);
    if (running === side) made = file;
    return rest;
  } finally {
    side.stop();
    if (running === side) running = null;
  }
}

/** Ends the job that runs, and lets go of the file of the last one. */
export function stopXbox() {
  const side = running;
  running = made = null;
  side?.stop();
}

/** The file that was made. */
export function xboxFile(): Blob {
  if (!made) throw new Error("The file is not here any more: export the level again.");
  return made;
}
