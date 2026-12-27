// Remembering the visitor's disc between visits, where the browser can
// (the File System Access API: Chromium browsers). The handle to their own
// file or folder is kept in this site's IndexedDB. An allowed handle can be read on startup. A handle that
// needs the browser to ask again waits for a click. Elsewhere the page keeps using a plain file input. The
// record also keeps how the disc's last boot went (./bootMark.ts): a disc
// whose boot broke is not started by itself again.

import { isFont } from "./files";
import { sameDisc, type DiscId, type Marked } from "./bootMark";
import type { KeptImage } from "./discCopy";
import type { ExtraKind } from "./extraDiscs";

type Handle =FileSystemFileHandle | FileSystemDirectoryHandle;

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

export interface Remembered extends Marked { handle: Handle }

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
export const readCopy = async (): Promise<KeptImage | null> =>
  (await tx("readonly", (s) => s.get(COPY)) as KeptImage | undefined) ?? null;
export const publishCopy = async (record: KeptImage) => { const { boot } = await imageBoot(record);
  await tx("readwrite", (s) => s.put({ ...record, boot }, COPY)); };
export const clearCopy = async () => { await tx("readwrite", (s) => s.delete(COPY)); };

/** Reclaim the private soundtrack copy made by older versions of Home. */
export async function discardLegacyScore() {
  await tx("readwrite", s => s.delete("mainmenu-score-v1")).catch(() => {});
}

export async function forget(): Promise<void> {
  if (canRemember()) await tx("readwrite", (s) => s.delete("last")).catch(() => {});
}

async function keep(r: Remembered) {
  await tx("readwrite", (s) => s.put(r, "last")).catch(() => {});
}

/** Which disc the record is (`bootMark.ts`, `sameDisc`). */
export const discId = (r: Remembered): DiscId => ({ kind: r.kind, name: r.name, size: r.size, modified: r.modified });

/** Keep the boot mark with its matching source, in one transaction. */
export async function mark(id: DiscId, change: (r: Marked) => Marked): Promise<void> {
  try {
    const d = await db();
    await new Promise<void>((ok, err) => {
      const t = d.transaction("disc", "readwrite");
      const s = t.objectStore("disc");
      const keys = ["last", COPY, "boot-image"];
      let matched = false;
      for (const key of keys) {
        const g = s.get(key);
        g.onsuccess = () => {
          const r = g.result as Marked | undefined;
          if (r && sameDisc(r, id)) {
            matched = true;
            const next = change(r);
            if (next !== r) s.put(next, key);
          } else if (key === "boot-image" && !matched) {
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
    tx("readonly", (s) => s.get("boot-image")).catch(() => null) as Promise<Marked | null>,
  ]);
  return sources.find((record) => record && sameDisc(record, id) && record.boot) ?? id;
}

/** Pick a disc image with the browser's picker and remember it. */
export async function pickIso(): Promise<File[]> {
  const [h] = await w.showOpenFilePicker!({
    id: "h2r-disc",
    types: [{ description: "Xbox disc image", accept: { "application/octet-stream": [".iso", ".xiso"] } }],
  });
  if (!h) return [];
  const f = await h.getFile();
  await keep({ kind: "iso", name: h.name, size: f.size, modified: f.lastModified, handle: h });
  return [f];
}

/** Pick a game folder with the browser's picker and remember it. */
export async function pickFolder(): Promise<File[]> {
  const h = await w.showDirectoryPicker!({ id: "h2r-folder" });
  await keep({ kind: "folder", name: h.name, handle: h });
  return filesIn(h);
}

/** Ask the browser to let the page read the remembered disc again; true when
 * it may. Call from a click (another page may then reopen it without one). */
export async function grant(r: Remembered): Promise<boolean> {
  const p = r.handle as unknown as Permissioned;
  const ask = { mode: "read" as const };
  return (await p.queryPermission?.(ask)) === "granted" || (await p.requestPermission?.(ask)) === "granted";
}

/** The remembered disc's files. Only a click may request permission. */
export async function reopen(r: Remembered, ask: boolean): Promise<File[] | null> {
  const p = r.handle as unknown as Permissioned;
  const mode = { mode: "read" as const };
  if ((await p.queryPermission?.(mode)) !== "granted") {
    if (!ask) return null;
    if ((await p.requestPermission?.(mode)) !== "granted") {
      throw new Error(`The browser didn't allow reading ${r.name} again. Open it from the menu instead.`);
    }
  }
  if (r.handle.kind === "file") return [await r.handle.getFile()];
  return filesIn(r.handle);
}

/** A folder's disc files (.xbe, .map, .iso, and everything in a fonts
 * folder), with their paths from the folder, a few levels deep. */
async function filesIn(dir: FileSystemDirectoryHandle, prefix = dir.name, depth = 0): Promise<File[]> {
  const out: File[] = [];
  const entries = (dir as unknown as { values(): AsyncIterable<Handle> }).values();
  for await (const h of entries) {
    const path = `${prefix}/${h.name}`;
    if (h.kind === "directory") {
      if (depth < 3) out.push(...(await filesIn(h, path, depth + 1)));
    } else if (/\.(xbe|map|iso|xiso)$/i.test(h.name) || isFont({ name: h.name, webkitRelativePath: path })) {
      const f = await h.getFile();
      // files.ts reads the path from webkitRelativePath, as a folder input sets it.
      Object.defineProperty(f, "webkitRelativePath", { value: path });
      out.push(f);
    }
  }
  return out;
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
