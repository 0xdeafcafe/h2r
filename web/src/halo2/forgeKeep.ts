// The map variants and prefabs a player saves in Forge, kept in this browser
// (docs/apps/web-runtime/web-forge.md, "Kept between visits"). One file in the
// origin private file system has them all, each a text by its path under the
// game's data root, the same path as on the desktop. The game worker gives them
// to the runtime before the boot (`h2rt_forge_put`) and takes each change
// (`h2rt_forge_files`). They never leave the browser but as a download.

import type { Store } from "./liftCache";

/** The one file. */
export const FORGE_FILES = "h2-forge-files.json";

/** Each file's text by its path, from the data root on. */
export type ForgeFiles = Record<string, string>;

const VARIANT = "h2mapvariant";
const PREFAB = "h2prefab";
const encoder = new TextEncoder();

/** The files kept, none for a store that has none. A store that does not read
 * is said, not taken for empty: the next save would lose what is in it. */
export async function loadForge(store: Store | null): Promise<ForgeFiles> {
  const bytes = await store?.get(FORGE_FILES);
  if (!bytes) return {};
  const files = JSON.parse(new TextDecoder().decode(bytes)) as unknown;
  if (!files || typeof files !== "object" || Array.isArray(files)) throw new Error("The Forge maps kept in this browser do not read");
  return files as ForgeFiles;
}

/** `kept` with what changed from `before` to `after`: another tab's own
 * changes stay. */
export function merged(kept: ForgeFiles, before: ForgeFiles, after: ForgeFiles): ForgeFiles {
  const out = { ...kept };
  for (const [path, text] of Object.entries(after)) if (before[path] !== text) out[path] = text;
  for (const path of Object.keys(before)) if (!(path in after)) delete out[path];
  return out;
}

/** Only one tab at a time changes the file, where the browser has locks. */
function alone<T>(job: () => Promise<T>): Promise<T> {
  const locks = (globalThis.navigator as Navigator | undefined)?.locks;
  return locks ? (locks.request(FORGE_FILES, job) as Promise<T>) : job();
}

/** Writes what changed from `before` to `after`; answers what is kept. */
export function saveForge(store: Store, before: ForgeFiles, after: ForgeFiles): Promise<ForgeFiles> {
  return alone(async () => {
    const files = merged(await loadForge(store), before, after);
    await store.put(FORGE_FILES, encoder.encode(JSON.stringify(files)));
    return files;
  });
}

/** One saved file, as the page lists it. */
export interface ForgeRow {
  path: string;
  kind: "variant" | "prefab";
  /** Its name in the game. */
  title: string;
  /** The map a variant is of. */
  map?: string;
  /** What a download is called: the desktop's file name. */
  file: string;
}

function describe(path: string, text: string): Omit<ForgeRow, "path" | "file"> | null {
  try {
    const doc = JSON.parse(text) as { title?: unknown; name?: unknown; base?: { map?: unknown } };
    if (path.endsWith(`.${VARIANT}`) && typeof doc.title === "string" && typeof doc.base?.map === "string") return { kind: "variant", title: doc.title, map: doc.base.map };
    if (path.endsWith(`.${PREFAB}`) && typeof doc.name === "string") return { kind: "prefab", title: doc.name };
  } catch { /* A file cut short: listed by its name. */ }
  return null;
}

/** The kept files, the maps first, each by its name. */
export function forgeRows(files: ForgeFiles): ForgeRow[] {
  return Object.entries(files)
    .map(([path, text]): ForgeRow => {
      const file = path.slice(path.lastIndexOf("/") + 1);
      const kind = path.endsWith(`.${PREFAB}`) ? "prefab" as const : "variant" as const;
      return { path, file, ...(describe(path, text) ?? { kind, title: file }) };
    })
    .sort((a, b) => b.kind.localeCompare(a.kind) || a.title.localeCompare(b.title));
}

const stem = (title: string) => title.toLowerCase().replace(/[^a-z0-9_-]+/g, "_").replace(/^_+|_+$/g, "").slice(0, 60) || "variant";

/** `files` with the file `name` a person picked, or why it is not one of
 * Forge's. The game checks the rest when it lists it. */
export function withImport(files: ForgeFiles, name: string, text: string): { files: ForgeFiles; row: ForgeRow } | { why: string } {
  const ending = name.slice(name.lastIndexOf(".") + 1).toLowerCase();
  if (ending !== VARIANT && ending !== PREFAB) return { why: `${name} is not a Forge file. A map ends in .${VARIANT} and a prefab in .${PREFAB}` };
  const got = describe(`x.${ending}`, text);
  if (!got) return { why: `${name} does not read as a Forge file` };
  const put = (path: string) => {
    const next = { ...files, [path]: text };
    return { files: next, row: forgeRows(next).find((r) => r.path === path)! };
  };
  if (got.kind === "prefab") {
    if (!/^[\w-]{1,64}$/.test(got.title)) return { why: `${name} has a name the game cannot keep` };
    return put(`forge/prefabs/${got.title}.${PREFAB}`);
  }
  if (!/^[a-z0-9_-]{1,64}$/i.test(got.map!)) return { why: `${name} names no map the game knows` };
  const folder = `map-variants/${got.map!.toLowerCase()}`;
  // The game has one map of a name, whatever its letters: the same one is
  // taken in place of the old, as the lobby's own save would ask.
  const same = forgeRows(files).find((r) => r.path.startsWith(`${folder}/`) && !r.path.startsWith(`${folder}/live/`) && r.title.toLowerCase() === got.title.toLowerCase());
  if (same) return put(same.path);
  for (let n = 1; ; n++) {
    const path = `${folder}/${stem(got.title)}${n > 1 ? `-${n}` : ""}.${VARIANT}`;
    if (!(path in files)) return put(path);
  }
}
