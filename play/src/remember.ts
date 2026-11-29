// Remembering the visitor's disc between visits, where the browser can
// (the File System Access API: Chromium browsers). The handle to their own
// file or folder is kept in this site's IndexedDB, alongside the compressed
// menu score for repeat visits. Opening it again asks the browser for permission, which needs a
// click, so the home screen offers "Continue with ..." rather than opening
// it by itself. Elsewhere the page keeps using a plain file input.

import { isFont } from "./files";

type Handle =FileSystemFileHandle | FileSystemDirectoryHandle;

interface PickerWindow {
  showOpenFilePicker?(o?: object): Promise<FileSystemFileHandle[]>;
  showDirectoryPicker?(o?: object): Promise<FileSystemDirectoryHandle>;
}
interface Permissioned {
  queryPermission?(o: { mode: "read" }): Promise<PermissionState>;
  requestPermission?(o: { mode: "read" }): Promise<PermissionState>;
}

const w = window as unknown as PickerWindow;

/** Whether this browser can keep a disc between visits. */
export const canRemember = () => typeof w.showOpenFilePicker === "function" && typeof w.showDirectoryPicker === "function" && "indexedDB" in window;

export interface Remembered { kind: "iso" | "folder"; name: string; handle: Handle }

function db(): Promise<IDBDatabase> {
  return new Promise((ok, err) => {
    const r = indexedDB.open("h2r", 1);
    r.onupgradeneeded = () => r.result.createObjectStore("disc");
    r.onsuccess = () => ok(r.result);
    r.onerror = () => err(r.error);
  });
}

async function tx<T>(mode: IDBTransactionMode, run: (s: IDBObjectStore) => IDBRequest<T>): Promise<T> {
  const d = await db();
  return new Promise((ok, err) => {
    const r = run(d.transaction("disc", mode).objectStore("disc"));
    r.onsuccess = () => ok(r.result);
    r.onerror = () => err(r.error);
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

/** Original ASF streams from the selected retail menu, kept only in this browser. */
export interface MenuScore { intro: Blob; loops: Blob[] }
const scoreKey = "mainmenu-score-v1";

export async function lastScore(): Promise<MenuScore | null> {
  try {
    const score = await tx("readonly", s => s.get(scoreKey)) as MenuScore | undefined;
    return score?.intro instanceof Blob && score.loops?.length === 4 &&
      score.loops.every(part => part instanceof Blob) ? score : null;
  } catch { return null; }
}

export async function keepScore(score: MenuScore) {
  await tx("readwrite", s => s.put(score, scoreKey)).catch(() => {});
}

export async function forgetScore() {
  await tx("readwrite", s => s.delete(scoreKey)).catch(() => {});
}

export async function forget(): Promise<void> {
  if (canRemember()) await tx("readwrite", (s) => s.delete("last")).catch(() => {});
}

async function keep(r: Remembered) {
  await tx("readwrite", (s) => s.put(r, "last")).catch(() => {});
}

/** Pick a disc image with the browser's picker and remember it. */
export async function pickIso(): Promise<File[]> {
  const [h] = await w.showOpenFilePicker!({
    id: "h2r-disc",
    types: [{ description: "Xbox disc image", accept: { "application/octet-stream": [".iso", ".xiso"] } }],
  });
  if (!h) return [];
  await keep({ kind: "iso", name: h.name, handle: h });
  return [await h.getFile()];
}

/** Pick a game folder with the browser's picker and remember it. */
export async function pickFolder(): Promise<File[]> {
  const h = await w.showDirectoryPicker!({ id: "h2r-folder" });
  await keep({ kind: "folder", name: h.name, handle: h });
  return filesIn(h);
}

/** The remembered disc's files, asking the browser for permission again. Call from a click. */
export async function reopen(r: Remembered): Promise<File[]> {
  const p = r.handle as unknown as Permissioned;
  const ask = { mode: "read" as const };
  if ((await p.queryPermission?.(ask)) !== "granted" && (await p.requestPermission?.(ask)) !== "granted") {
    throw new Error(`The browser didn't allow reading ${r.name} again. Open it from the menu instead.`);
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
