// The ready-made structures cut out of the visitor's own disc for Studio's
// Library (docs/apps/studio/structure-pack.md, "In the browser"): what
// `h2 structures pack` builds on a computer, a level at a time and only when
// the visitor asks for one. They are kept in this browser (fromDisc.ts), marked
// as built from the visitor's disc. They are the game's own geometry and
// pictures: they are never sent anywhere, and Studio does not put them in what
// it downloads.
//
// Studio has the lists, the shapes and a picture of each. The textures stay
// here, and go to the worker that builds a map with the structures in it.

import type { DiscFile, Heard, StructuresCut } from "../protocol";
import { SideWorker } from "../side";
import { ids, keep, kept } from "./fromDisc";
import { asFile, joined, parted, type Named } from "./madeMaps";
import type { OwnFile } from "./model";

/** A level's structures: the files of the pack by their path in it. */
export interface Structures {
  files: Named[];
  /** They were kept from an earlier cut. */
  kept: boolean;
  /** Why they could not be kept for the next time. */
  unkept?: string;
}

/** The pack's folder in Studio's files (structure-pack, `FOLDER`). */
const PACK = "/data/packages/disc-structures/";

/** `files` as one record: how long the list of them is, the list, and their
 * bytes one after another. */
export function boxed(files: readonly Named[]): Uint8Array {
  const { named, bytes } = joined(files);
  const list = new TextEncoder().encode(JSON.stringify(named));
  const out = new Uint8Array(4 + list.length + bytes.length);
  new DataView(out.buffer).setUint32(0, list.length, true);
  out.set(list, 4);
  out.set(bytes, 4 + list.length);
  return out;
}

/** The files that {@link boxed} made a record of. */
export function unboxed(record: Uint8Array): Named[] {
  const from = 4 + new DataView(record.buffer, record.byteOffset, 4).getUint32(0, true);
  const named = JSON.parse(new TextDecoder().decode(record.subarray(4, from))) as OwnFile[];
  return parted(named, record.subarray(from));
}

/** What Studio has of them: all but the textures. */
export const forStudio = (files: readonly Named[]) => files.filter((f) => !f.path.startsWith("textures/"));

/** The levels of the open disc whose structures are there: what each is kept
 * under, and its record when this browser did not keep it. */
const have = new Map<string, { key: string; record?: Blob }>();
let running: SideWorker | null = null;

/** The structures of `level`: as they were kept, or cut out of `files`, whose
 * first is its map. */
export async function structures(level: string, files: DiscFile[], heard: (at: Heard) => void): Promise<Structures> {
  stopStructures();
  const side = new SideWorker();
  running = side;
  try {
    const key = await side.ask<string>({ op: "structures.key", files, level });
    const had = await kept("structures", level, key).catch(() => null);
    if (had) {
      have.set(level, { key });
      return { files: unboxed(had), kept: true };
    }
    const cut = await side.ask<StructuresCut>({ op: "structures.cut", files, level }, heard);
    const made = parted(cut.files, new Uint8Array(cut.bytes));
    const record = boxed(made);
    try {
      await keep("structures", level, key, record);
      have.set(level, { key });
      return { files: made, kept: false };
    } catch (e) {
      have.set(level, { key, record: new Blob([record as BlobPart]) });
      return { files: made, kept: false, unkept: (e as Error | null)?.message ?? "there is no room" };
    }
  } finally {
    side.stop();
    if (running === side) running = null;
  }
}

/** Which of `levels` this browser may keep structures of. */
export async function keptLevels(levels: readonly string[]): Promise<string[]> {
  const there = await ids("structures").catch(() => new Set<string>());
  return levels.filter((level) => there.has(level));
}

/** The structures of `level` when they were kept, cut out of the same map as
 * the first of `files`. */
export async function keptOf(side: SideWorker, level: string, files: DiscFile[]): Promise<Named[] | null> {
  const key = await side.ask<string>({ op: "structures.key", files, level });
  const had = await kept("structures", level, key);
  if (!had) return null;
  have.set(level, { key });
  return unboxed(had);
}

/** The structures of `levels` for a worker that builds a map with them. */
export async function structureFiles(levels: readonly string[]): Promise<DiscFile[]> {
  const out: DiscFile[] = [];
  for (const level of levels) {
    const at = have.get(level);
    const record = at?.record ? new Uint8Array(await at.record.arrayBuffer()) : at && (await kept("structures", level, at.key));
    if (!record) throw new Error(`The structures of ${level} are not cut from your disc yet: cut them in the Library, under Structures.`);
    for (const f of unboxed(record)) out.push(asFile(PACK + f.path, f.bytes.slice()));
  }
  return out;
}

/** Ends the cut that runs: nothing of it is kept. */
export function stopStructures() {
  running?.stop();
  running = null;
}

/** Another disc is open: what was cut out of the last one is not of it. */
export function forgetStructures() {
  stopStructures();
  have.clear();
}
