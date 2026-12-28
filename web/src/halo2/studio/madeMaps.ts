// The maps a visitor builds here (docs/apps/studio-web/web-editor.md, "A map
// made here"). `starter_map` builds one out of the open disc in a worker of its
// own (crates/apps/h2-web/src/made_maps.rs), which ends with the build and gives
// its memory back.
//
// Studio has the files of the map's package but one: the map itself, the
// package's first layer, is tens of megabytes made of the visitor's own game.
// It is kept in this browser (fromDisc.ts), marked as built from their disc,
// and is never sent anywhere. Studio names it by its SHA-256, as the package's
// manifest does.

import type { DiscFile, Heard, MapBuilt } from "../protocol";
import { SideWorker } from "../side";
import { drop, ids, keep, kept } from "./fromDisc";
import type { OwnFile } from "./model";

/** One of Studio's files and its bytes. */
export interface Named { path: string; bytes: Uint8Array }

/** A map's package, as Studio hands it over. */
export interface Package {
  name: string;
  /** The SHA-256 of its map. */
  layer: string;
  /** Those of the maps it took the place of, which can be brought back. */
  kept: string[];
  files: Named[];
}

export interface Built {
  name: string;
  notes: string[];
  /** Studio's files that are new or changed, without the map. */
  files: Named[];
  gone: string[];
  /** Why the browser does not have the map for the next visit. */
  unkept?: string;
}

/** Where a package's own map is. */
export const layerPath = (name: string) => `/data/maps/${name}/${name}.map`;

/** What a map is kept as. One that is built again is kept beside the one
 * before, which the package still names until Studio's files are kept too. */
const idOf = (name: string, layer: string) => `${name}/${layer}`;

/** The files that `named` lists, each as long as it says, one after another in
 * `bytes`. */
export function parted(named: readonly OwnFile[], bytes: Uint8Array): Named[] {
  let at = 0;
  return named.map(({ path, len }) => ({ path, bytes: bytes.subarray(at, (at += len)) }));
}

/** `files` as one buffer and what is where in it. */
export function joined(files: readonly Named[]): { named: OwnFile[]; bytes: Uint8Array } {
  const bytes = new Uint8Array(files.reduce((n, f) => n + f.bytes.length, 0));
  let at = 0;
  for (const f of files) {
    bytes.set(f.bytes, at);
    at += f.bytes.length;
  }
  return { named: files.map((f) => ({ path: f.path, len: f.bytes.length })), bytes };
}

/** The maps built since the page opened, which a browser with no room has
 * nowhere else. */
const built = new Map<string, Blob>();
let running: SideWorker | null = null;

/** One of Studio's files as a worker takes it. */
export const asFile = (path: string, part: BlobPart): DiscFile => ({ name: path, file: new File([part], path) });

/** The package's files for a worker, its map among them. */
export async function filesOf(p: Package): Promise<DiscFile[]> {
  const id = idOf(p.name, p.layer);
  const map = built.get(id) ?? (await kept("maps", id, p.layer));
  if (!map) throw new Error(`This browser does not have the map ${p.name} any more: it was built from your disc and is kept nowhere else.`);
  return [asFile(layerPath(p.name), map as BlobPart), ...p.files.map((f) => asFile(f.path, f.bytes.slice()))];
}

/** Does `ask` (`made_maps::Ask`) over `disc`, every map of the open disc by its
 * file name in small letters, and the package it changes, if it does one. */
export async function build(ask: unknown, disc: DiscFile[], own: Package | null, heard: (at: Heard) => void): Promise<Built> {
  stopBuild();
  const side = new SideWorker();
  running = side;
  try {
    const files = [...disc, ...(own ? await filesOf(own) : [])];
    const r = await side.ask<MapBuilt>({ op: "map.build", files, ask: JSON.stringify(ask) }, heard);
    const all = parted(r.files, new Uint8Array(r.bytes));
    const map = all.find((f) => f.path === layerPath(r.name));
    let unkept: string | undefined;
    if (map && r.layer) {
      const id = idOf(r.name, r.layer);
      const bytes = map.bytes.slice();
      built.set(id, new Blob([bytes]));
      try {
        await keep("maps", id, r.layer, bytes);
      } catch (e) {
        unkept = (e as Error | null)?.message ?? "there is no room";
      }
    }
    return { name: r.name, notes: r.notes, files: all.filter((f) => f !== map), gone: r.gone, unkept };
  } finally {
    side.stop();
    if (running === side) running = null;
  }
}

/** Ends the build that runs: nothing of it is kept. */
export function stopBuild() {
  running?.stop();
  running = null;
}

/** The whole map of a package, with what is saved in the package on it. */
export async function whole(p: Package): Promise<File> {
  const side = new SideWorker();
  try {
    const files = await filesOf(p);
    const blob = await side.ask<Blob>({ op: "map.whole", files, name: p.name });
    return new File([blob], `${p.name}.map`);
  } finally {
    side.stop();
  }
}

/** Lets go of every map kept for `name` but those of `layers`. */
export async function forget(name: string, layers: readonly string[]): Promise<void> {
  const stays = new Set(layers.map((layer) => idOf(name, layer)));
  const goes = (id: string) => id.startsWith(`${name}/`) && !stays.has(id);
  for (const id of [...built.keys()].filter(goes)) built.delete(id);
  for (const id of [...(await ids("maps"))].filter(goes)) await drop("maps", id);
}

/** Whether a map of `name` was built since the page opened: the package Studio
 * has kept may still name the one before. */
export const isNew = (name: string) => [...built.keys()].some((id) => id.startsWith(`${name}/`));
