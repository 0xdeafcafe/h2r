// The grid room a tag is tried in (docs/tools/try-range/try-range.md), made
// out of the level that is open in a worker of its own: it holds the level and
// the room at once, and gives the memory back when it ends.

import type { DiscFile } from "../protocol";
import { SideWorker } from "../side";
import type { RangeAsk } from "./model";

/** The room as a map file. `level` is the level as it is here, or null for the
 * disc's own; `disc` is every map of the disc by its name in small letters, and
 * `name` is the level's among them. */
export async function tryRange(ask: RangeAsk, name: string, level: Blob | null, disc: readonly DiscFile[]): Promise<Blob> {
  const own = disc.find((f) => f.name === name);
  const first = level ? { name, file: new File([level], name) } : own;
  if (!first) throw new Error("Open a level to try the tag in");
  const side = new SideWorker();
  try {
    return await side.ask<Blob>({ op: "try.range", files: [first, ...disc.filter((f) => f !== own)], ask: JSON.stringify(ask) });
  } finally {
    side.stop();
  }
}
