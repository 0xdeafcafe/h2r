// The visitor's other discs, beside Halo 2's: the Multiplayer Map Pack,
// Halo 1 and Halo 3 (docs/apps/web-runtime/web-content.md, "Other discs").
// Each is the visitor's own file, never served; the worker holds each under
// its own read handle and the runtime reads it through its own SharedDisc
// (crates/apps/web-runtime/src/extra.rs). Pure, so test/halo2/extraDiscs.test.ts
// covers it without a browser.

/** The discs. The order is the runtime's `extra::Kind` code. */
import type { ImportKey, ImportStep } from "./installState";

export const EXTRA_KINDS = ["mappack", "halo1", "halo3"] as const;
export type ExtraKind = (typeof EXTRA_KINDS)[number];

/** What the page says about each. */
export const EXTRA_INFO: Record<ExtraKind, { label: string; hint: string }> = {
  mappack: { label: "Multiplayer Map Pack", hint: "Your own Halo 2 Multiplayer Map Pack disc" },
  halo1: { label: "Halo: Combat Evolved", hint: "Your own Halo 1 disc" },
  halo3: { label: "Halo 3", hint: "Your own Halo 3 disc" },
};

/** The runtime's `h2rt_extra_disc` code for a disc. */
export const extraCode = (k: ExtraKind) => EXTRA_KINDS.indexOf(k);

/** The worker's read handle for a disc: Halo 2's is 1 (gameWorker.ts, `DISC`). */
export const extraHandle = (k: ExtraKind) => 2 + extraCode(k);

/** The discs added, by kind. */
export type ExtraFiles = Partial<Record<ExtraKind, File>>;

/** The file the worker holds under `handle`, among Halo 2's `disc` and the extras'. */
export function fileOf(handle: number, disc: File | null, extras: ExtraFiles | undefined): File | null {
  if (handle === 1) return disc;
  const kind = EXTRA_KINDS.find((k) => extraHandle(k) === handle);
  return (kind && extras?.[kind]) || null;
}

/** An extra disc must be one image: a folder or several files are refused with why. */
export function extraImage(files: readonly { name: string }[]): { ok: true; file: (typeof files)[number] } | { ok: false; why: string } {
  const images = files.filter((f) => /\.(iso|xiso)$/i.test(f.name));
  if (images.length !== 1) return { ok: false, why: "Pick one disc image (.iso or .xiso)." };
  return { ok: true, file: images[0]! };
}

/** The discs added this visit, shared by the page's menu and the game that starts. */
const added: ExtraFiles = {};
const listeners = new Set<() => void>();

export const addedDiscs = (): Readonly<ExtraFiles> => ({ ...added });
export function addDisc(kind: ExtraKind, file: File) {
  added[kind] = file;
  listeners.forEach((f) => f());
}
export function removeDisc(kind: ExtraKind) {
  delete added[kind];
  listeners.forEach((f) => f());
}
/** Hear of each change; the returned function stops it. */
export function onDiscs(f: () => void): () => void {
  listeners.add(f);
  return () => listeners.delete(f);
}

// Loose map folders (discFolder.ts): Halo PC and Custom Edition levels, for
// the Halo 1 import. The worker holds each map under its own handle from
// FOLDER_HANDLES and tells the runtime its path in the folder
// (`h2rt_source_file`; docs/apps/web-runtime/web-content.md, "Other discs").

/** The runtime's `h2rt_source_file` kind for a folder's maps. */
export const FOLDER_KINDS = { h1maps: 0 } as const;
export type FolderKind = keyof typeof FOLDER_KINDS;

/** A folder of loose maps added: its path from the picked folder and its files. */
export interface MapFolder {
  kind: FolderKind;
  path: string;
  files: File[];
}

/** The first handle of a folder's map: after Halo 2's and the extra discs'. */
export const FOLDER_HANDLES = 16;

/** Each added folder's maps with their handles and paths, in order. */
export function folderFiles(folders: readonly MapFolder[] | undefined): { handle: number; kind: number; path: string; file: File }[] {
  return (folders ?? []).flatMap((d) => d.files).map((file, i) => {
    const d = folders!.find((x) => x.files.includes(file))!;
    // The runtime mounts it at `/sources/<path>`: the folder's last name and the file's.
    const path = `${d.path.split("/").pop() || d.path}/${file.name}`;
    return { handle: FOLDER_HANDLES + i, kind: FOLDER_KINDS[d.kind], path, file };
  });
}

let folders: MapFolder[] = [];
export const addedFolders = (): readonly MapFolder[] => folders;
export function setFolders(next: MapFolder[]) {
  folders = next;
  listeners.forEach((f) => f());
}

/** The import steps a boot runs before `h2rt_init`, in order, with the
 * runtime's step codes (`h2rt_import`): Halo 2's tags first, which both
 * other games' levels name, then each game chosen. Skipped games have none. */
export function importPlan(chosen: { halo1: boolean; halo3: boolean }): (ImportStep & { code: number })[] {
  const step = (code: number, key: ImportKey, name: string) => ({ code, key, name, state: "waiting" as const, done: 0, total: 0, current: "" });
  if (!chosen.halo1 && !chosen.halo3) return [];
  return [
    step(0, "import:halo2", "Extracting Halo 2's tags"),
    ...(chosen.halo1 ? [step(2, "import:halo1", "Converting Halo 1")] : []),
    ...(chosen.halo3 ? [step(3, "import:halo3", "Converting Halo 3")] : []),
  ];
}
