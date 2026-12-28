// A package built on the levels of the open disc
// (docs/apps/studio-web/web-editor.md, "A package built"), one after another in
// a worker of its own (crates/apps/h2-web/src/package_build.rs). A built level
// is the disc's file with the build's bytes between, so it takes little memory
// and no storage: it is here until the next build, another disc or the end of
// the visit, and goes nowhere but into the visitor's downloads.

import type { DiscFile, Heard, LevelBuilt, LevelRow } from "../protocol";
import { SideWorker } from "../side";
import type { Named } from "./madeMaps";

/** What Studio asks to build (crates/apps/h2-web/src/package_build.rs, `Ask`). */
export interface PackageAsk { id: string; packages: string[]; maps: string[]; bumps: number[][] }

let running: SideWorker | null = null;
/** The levels of the last build, by the names their rows have. */
let built = new Map<string, Blob>();

/** A level's name: its file's, without `.map`. */
const levelName = (file: string) => file.replace(/\.[^.]*$/, "");

/** Builds the package of `ask` on the levels of `disc`, every map of the open
 * disc by its file name in small letters, and answers a row for each one it
 * has something for. `own` has the packages' files, and `donors` the converted
 * levels a tag comes out of, which none is built on. */
export async function buildPackage(ask: PackageAsk, disc: readonly DiscFile[], own: readonly Named[], donors: readonly DiscFile[], heard: (at: Heard) => void): Promise<LevelRow[]> {
  stopPackage();
  built = new Map();
  const files = own.map(({ path, bytes }) => ({ name: path, file: new File([bytes.slice()], path) }));
  const levels = ask.maps.length > 0 ? disc.filter((f) => ask.maps.includes(f.name)) : disc;
  if (levels.length === 0) throw new Error("The level is not on the open disc.");
  let side = new SideWorker();
  running = side;
  const rows: LevelRow[] = [];
  try {
    for (const [done, level] of levels.entries()) {
      const map = levelName(level.name);
      heard({ doing: `Building ${map}`, done, of: levels.length });
      const began = performance.now();
      try {
        const got = await side.ask<LevelBuilt | null>({ op: "package.level", files: [...files, level, ...disc.filter((f) => f !== level), ...donors], ask: JSON.stringify(ask) });
        if (!got) continue;
        rows.push({ ...got.row, took_ms: Math.round(performance.now() - began) });
        if (!got.file) continue;
        built.set(got.row.map, got.file);
        // The next has a worker of its own, with all of the memory.
        side.stop();
        running = side = new SideWorker();
      } catch (e) {
        if (running !== side) throw e;
        // The level is too large, or its build broke the module: the next has
        // a worker that is whole.
        rows.push({ map, touched: true, problems: [(e as Error | null)?.message ?? String(e)] });
        side.stop();
        running = side = new SideWorker();
      }
    }
    return rows;
  } finally {
    side.stop();
    if (running === side) running = null;
  }
}

/** Ends the build that runs. */
export function stopPackage() {
  const side = running;
  running = null;
  side?.stop();
}

/** Lets go of the levels that are built: another disc is open. */
export function forgetLevels() {
  stopPackage();
  built = new Map();
}

/** The level `map` as the last build made it, a file to download. */
export function builtLevel(map: string): File {
  const blob = built.get(map);
  if (!blob) throw new Error(`${map} is not built any more: build the package again.`);
  return new File([blob], `${map}.map`);
}
