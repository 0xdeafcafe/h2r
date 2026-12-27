// The browser game and Studio share the read-only place and disc copy in
// the h2r IndexedDB disc store. File objects stay in the current page,
// except for the browser-private copy the visitor explicitly asks to keep.

import { folderFiles, type DiscHandle } from "./gameFolder";
import { sameDisc, type DiscId, type Marked } from "./bootMark";
import type { KeptImage } from "./discCopy";
import type { ExtraKind } from "./extraDiscs";

interface PickerWindow {
  showOpenFilePicker?(o?: object): Promise<FileSystemFileHandle[]>;
  showDirectoryPicker?(o?: object): Promise<FileSystemDirectoryHandle>;
}
interface Permissioned {
  queryPermission?(o: { mode: "read" }): Promise<PermissionState>;
  requestPermission?(o: { mode: "read" }): Promise<PermissionState>;
}

const w = globalThis as unknown as PickerWindow;

/** Whether this browser can keep a disc between visits. */
export const canRemember = () => typeof w.showOpenFilePicker === "function" && typeof w.showDirectoryPicker === "function" && "indexedDB" in globalThis;

export type PlaceMode = "iso-file" | "iso-directory" | "game-directory";

export interface Remembered extends Marked {
  handle: DiscHandle;
  place?: PlaceMode;
  placeId?: string;
  isoPath?: string;
}

function db(): Promise<IDBDatabase> {
  return new Promise((ok, err) => {
    // Version 2 adds the other discs' store ("extra", one record a kind).
    const r = indexedDB.open("h2r", 2);
    r.onupgradeneeded = () => {
      for (const name of ["disc", "extra"]) if (!r.result.objectStoreNames.contains(name)) r.result.createObjectStore(name);
    };
    r.onsuccess = () => ok(r.result);
    r.onerror = () => err(r.error);
  });
}

async function tx<T>(mode: IDBTransactionMode, run: (s: IDBObjectStore) => IDBRequest<T>): Promise<T> {
  const d = await db();
  return new Promise((ok, err) => {
    const t = d.transaction("disc", mode);
    const r = run(t.objectStore("disc"));
    t.oncomplete = () => { d.close(); ok(r.result); };
    t.onabort = () => { d.close(); err(t.error); };
  });
}

export async function last(): Promise<Remembered | null> {
  if (!canRemember()) return null;
  try {
    return ((await tx("readonly", (s) => s.get("last"))) as Remembered | undefined) ?? null;
  } catch {
    return null;
  }
}

// The OPFS file and its publication record belong to the same disc as
// the remembered handle. The IDB transaction must commit before it is opened.
const COPY = "kept-image";
const bootKey = (id: DiscId) => JSON.stringify(["boot", id.kind, id.name, id.size, id.modified]);
export const readCopy = async (): Promise<KeptImage | null> =>
  (await tx("readonly", (s) => s.get(COPY)) as KeptImage | undefined) ?? null;
export async function publishCopy(record: KeptImage) {
  const d = await db();
  return new Promise<void>((ok, err) => {
    const t = d.transaction("disc", "readwrite");
    const s = t.objectStore("disc");
    const handle = s.get("last");
    const other = s.get(bootKey(record));
    other.onsuccess = () => {
      const remembered = handle.result as Remembered | undefined;
      const boot = remembered && sameDisc(remembered, record) && remembered.boot
        ? remembered.boot : (other.result as Marked | undefined)?.boot;
      s.put({ ...record, boot }, COPY);
    };
    t.oncomplete = () => { d.close(); ok(); };
    t.onabort = () => { d.close(); err(t.error); };
  });
}
export const clearCopy = async () => { await tx("readwrite", (s) => s.delete(COPY)); };

/** Reclaim the private soundtrack copy made by older versions of Home. */
export async function discardLegacyScore() {
  await tx("readwrite", s => s.delete("mainmenu-score-v1")).catch(() => {});
}

export async function forget(): Promise<void> {
  if (canRemember()) await tx("readwrite", (s) => s.delete("last"));
}

export async function savePlace(handle: DiscHandle, place: PlaceMode, files: readonly File[]) {
  const identity = handle.kind === "file" && files[0]
    ? { size: files[0].size, modified: files[0].lastModified }
    : {};
  const record: Remembered = {
    ...identity, name: handle.name, kind: handle.kind === "file" ? "iso" : "folder",
    handle, place, placeId: crypto.randomUUID(),
  };
  await tx("readwrite", (s) => s.put(record, "last"));
  return record;
}

/** Store a relative path only if its directory is still the shared place. */
export async function saveIsoPath(record: Remembered, path: string) {
  const d = await db();
  return new Promise<void>((ok, err) => {
    const t = d.transaction("disc", "readwrite");
    const s = t.objectStore("disc");
    const get = s.get("last");
    get.onsuccess = () => {
      const current = get.result as Remembered | undefined;
      if (current?.placeId === record.placeId && current) s.put({ ...current, isoPath: path }, "last");
    };
    t.oncomplete = () => { d.close(); ok(); };
    t.onabort = () => { d.close(); err(t.error); };
  });
}

/** Keep the boot mark with its matching source, in one transaction. */
export async function mark(id: DiscId, change: (r: Marked) => Marked): Promise<void> {
  try {
    const d = await db();
    await new Promise<void>((ok, err) => {
      const t = d.transaction("disc", "readwrite");
      const s = t.objectStore("disc");
      const fallback = bootKey(id);
      const keys = ["last", COPY, fallback];
      let matched = false;
      for (const key of keys) {
        const g = s.get(key);
        g.onsuccess = () => {
          const r = g.result as Marked | undefined;
          if (r && sameDisc(r, id)) {
            matched = true;
            const next = change(r);
            if (next !== r) {
              if (key === fallback && !next.boot) s.delete(key);
              else s.put(next, key);
            }
          } else if (key === fallback && !matched) {
            const next = change(id);
            if (next.boot) s.put(next, key);
          }
        };
      }
      t.oncomplete = () => { d.close(); ok(); };
      t.onabort = () => { d.close(); err(t.error); };
    });
  } catch {
    // When storage is unavailable the current page can still keep the mark.
  }
}

export async function imageBoot(id: DiscId): Promise<Marked> {
  const sources = await Promise.all([
    last(), readCopy().catch(() => null),
    tx("readonly", (s) => s.get(bootKey(id))).catch(() => null) as Promise<Marked | null>,
  ]);
  return sources.find((record) => record && sameDisc(record, id) && record.boot) ?? id;
}

/** Pick the place itself. The directory picker always requests read access. */
export async function pickPlaceHandle(mode: PlaceMode): Promise<DiscHandle | null> {
  if (mode !== "iso-file") return w.showDirectoryPicker!({ id: "h2r-folder", mode: "read" });
  const [handle] = await w.showOpenFilePicker!({
    id: "h2r-disc",
    types: [{ description: "Xbox disc image", accept: { "application/octet-stream": [".iso", ".xiso"] } }],
  });
  return handle ?? null;
}

export async function placePermission(handle: DiscHandle, ask: boolean): Promise<PermissionState> {
  const p = handle as unknown as Permissioned;
  const mode = { mode: "read" as const };
  const permission = (await p.queryPermission?.(mode)) ?? "prompt";
  return permission === "prompt" && ask ? (await p.requestPermission?.(mode)) ?? permission : permission;
}

export function readPlaceFiles(handle: DiscHandle): Promise<File[]> {
  return handle.kind === "file" ? handle.getFile().then((file) => [file]) : folderFiles(handle);
}

// The other discs (extraDiscs.ts): one remembered record a kind, in their
// own store, so Halo 2's "Continue" and boot mark are untouched.

export interface RememberedExtra { kind: ExtraKind; name: string; size: number; handle: FileSystemFileHandle }

async function extraTx<T>(mode: IDBTransactionMode, run: (s: IDBObjectStore) => IDBRequest<T>): Promise<T> {
  const d = await db();
  return new Promise((ok, err) => {
    const r = run(d.transaction("extra", mode).objectStore("extra"));
    r.onsuccess = () => ok(r.result);
    r.onerror = () => err(r.error);
  });
}

/** The other discs an earlier visit remembered. */
export async function lastExtras(): Promise<RememberedExtra[]> {
  if (!canRemember()) return [];
  try {
    return (await extraTx("readonly", (s) => s.getAll())) as RememberedExtra[];
  } catch {
    return [];
  }
}

export async function forgetExtra(kind: ExtraKind): Promise<void> {
  if (canRemember()) await extraTx("readwrite", (s) => s.delete(kind)).catch(() => {});
}

/** Pick a disc image for `kind` with the browser's picker and remember it. */
export async function pickExtra(kind: ExtraKind): Promise<File> {
  const [h] = await w.showOpenFilePicker!({
    id: `h2r-${kind}`,
    types: [{ description: "Xbox disc image", accept: { "application/octet-stream": [".iso", ".xiso"] } }],
  });
  if (!h) throw new DOMException("No file picked", "AbortError");
  const f = await h.getFile();
  const rec: RememberedExtra = { kind, name: h.name, size: f.size, handle: h };
  await extraTx("readwrite", (s) => s.put(rec, kind)).catch(() => {});
  return f;
}

/** A remembered extra disc's file. With `ask` (from a click) the browser may
 * be asked for permission; without, only a permission already granted
 * opens it, else null. */
export async function reopenExtra(r: RememberedExtra, ask: boolean): Promise<File | null> {
  const p = r.handle as unknown as Permissioned;
  const mode = { mode: "read" as const };
  if ((await p.queryPermission?.(mode)) !== "granted") {
    if (!ask || (await p.requestPermission?.(mode)) !== "granted") return null;
  }
  try {
    return await r.handle.getFile();
  } catch {
    return null;
  }
}
