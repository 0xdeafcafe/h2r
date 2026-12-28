// What Studio made of the visitor's own disc, kept in this browser so that it
// is made once (docs/apps/studio-web/web-editor.md, "What is kept"): the
// buildings cut out of a level (buildings.ts), its ready-made structures
// (structures.ts), the tags each map holds (tagLists.ts), what each can place
// (palettes.ts), the game's pictures (pictures.ts) and the maps the visitor
// builds (madeMaps.ts). Each record is marked as built from the visitor's
// disc. It is never sent anywhere, and Studio does not put it in what it
// downloads.

const STORES = ["levels", "tags", "maps", "structures", "palettes", "pictures"] as const;
export type Store = (typeof STORES)[number];

/** The mark on each record. */
const FROM = "built from your disc";

/** One record. `key` names the map it was made from and the reader that made
 * it. */
interface Row {
  key: string;
  from: string;
  bytes: Uint8Array;
}

function db(): Promise<IDBDatabase> {
  return new Promise((ok, err) => {
    // A database of its own, so it can be dropped without the visitor's work.
    const r = indexedDB.open("h2studio-from-your-disc", 5);
    r.onupgradeneeded = () => {
      for (const store of STORES) if (!r.result.objectStoreNames.contains(store)) r.result.createObjectStore(store);
    };
    r.onsuccess = () => ok(r.result);
    r.onerror = () => err(r.error);
  });
}

/** One request to `store` of a database that is closed after it. */
async function read<T>(store: Store, ask: (s: IDBObjectStore) => IDBRequest): Promise<T> {
  const d = await db();
  try {
    return await new Promise<T>((ok, err) => {
      const r = ask(d.transaction(store, "readonly").objectStore(store));
      r.onsuccess = () => ok(r.result as T);
      r.onerror = () => err(r.error);
    });
  } finally {
    d.close();
  }
}

/** The bytes kept as `id`, when they were made from what `key` names. */
export async function kept(store: Store, id: string, key: string): Promise<Uint8Array | null> {
  if (!("indexedDB" in globalThis)) return null;
  const row = await read<Row | undefined>(store, (s) => s.get(id));
  return row?.key === key ? row.bytes : null;
}

/** What records of `store` there are. */
export async function ids(store: Store): Promise<Set<string>> {
  if (!("indexedDB" in globalThis)) return new Set();
  return new Set(await read<string[]>(store, (s) => s.getAllKeys()));
}

async function write(store: Store, change: (s: IDBObjectStore) => void): Promise<void> {
  const d = await db();
  try {
    await new Promise<void>((ok, err) => {
      const t = d.transaction(store, "readwrite");
      change(t.objectStore(store));
      t.oncomplete = () => ok();
      t.onabort = () => err(t.error);
    });
  } finally {
    d.close();
  }
}

/** Keeps `bytes` in the place of what was kept as `id` before. */
export const keep = (store: Store, id: string, key: string, bytes: Uint8Array): Promise<void> =>
  write(store, (s) => s.put({ key, from: FROM, bytes } satisfies Row, id));

/** Lets go of what is kept as `id`. */
export const drop = (store: Store, id: string): Promise<void> => write(store, (s) => s.delete(id));
