// What Studio's tools wrote, kept in this site's IndexedDB from one visit to
// the next (docs/apps/studio-web/web-editor.md, "What is kept"). Studio says
// which file changed (crates/apps/studio/src/web/kept.rs); each is a record
// by its path. Nothing of a disc is kept here.

const STORE = "files";

function db(): Promise<IDBDatabase> {
  return new Promise((ok, err) => {
    // A database of its own: the site's others change their versions.
    const r = indexedDB.open("h2studio", 1);
    r.onupgradeneeded = () => r.result.createObjectStore(STORE);
    r.onsuccess = () => ok(r.result);
    r.onerror = () => err(r.error);
  });
}

/** The changes of one frame, by path: they are written together, so a page
 * that closes halfway leaves the files of the frame before. */
export class Batch<T> {
  private next = new Map<string, T | null>();

  /** Adds a change. True when it is the first since the last `take`. */
  put(path: string, bytes: T | null): boolean {
    this.next.set(path, bytes);
    return this.next.size === 1;
  }

  take(): Map<string, T | null> {
    const out = this.next;
    this.next = new Map();
    return out;
  }
}

const batch = new Batch<Uint8Array>();

async function write(changes: Map<string, Uint8Array | null>): Promise<void> {
  const d = await db();
  try {
    await new Promise<void>((ok, err) => {
      const t = d.transaction(STORE, "readwrite");
      const s = t.objectStore(STORE);
      for (const [path, bytes] of changes) {
        if (bytes) s.put(bytes, path);
        else s.delete(path);
      }
      t.oncomplete = () => ok();
      t.onabort = () => err(t.error);
    });
  } finally {
    d.close();
  }
}

/** Keep `bytes` as the file at `path`, or drop it. Settles once it is
 * written with the rest of the frame's; a later one of a frame at once. */
export async function keep(path: string, bytes: Uint8Array | null): Promise<void> {
  if (!batch.put(path, bytes)) return;
  await Promise.resolve();
  try {
    await write(batch.take());
  } catch (e) {
    const why = (e as Error | null)?.message ?? "no room";
    throw new Error(`This browser could not keep what you made: ${why}. Download it before you close the page.`);
  }
}

/** Every file kept, by path. None where the browser has no IndexedDB. */
export async function kept(): Promise<{ path: string; bytes: Uint8Array }[]> {
  if (!("indexedDB" in globalThis)) return [];
  const d = await db();
  try {
    return await new Promise((ok, err) => {
      const out: { path: string; bytes: Uint8Array }[] = [];
      const r = d.transaction(STORE, "readonly").objectStore(STORE).openCursor();
      r.onsuccess = () => {
        const at = r.result;
        if (!at) return ok(out);
        out.push({ path: String(at.key), bytes: at.value as Uint8Array });
        at.continue();
      };
      r.onerror = () => err(r.error);
    });
  } finally {
    d.close();
  }
}
