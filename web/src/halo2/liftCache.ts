// The lifted module, kept in the visitor's browser between visits
// (docs/runtime/web-runtime/web-runtime.md, "In the page"): the game worker
// (gameWorker.ts) lifts default.xbe once and later visits take the module
// from the origin's private file system instead of lifting again. The lift
// is a pure function of the XBE's bytes and the lifter's (crates/apps/lift-web
// built to wasm32, which carries the generator and its options), so the
// entry is named by the SHA-256 of both: a new disc or a new lifter misses.
// One entry is kept; storing a new one deletes the others. A store that
// fails only costs the next visit a lift. The module never leaves the
// visitor's browser.

/** Where entries live: the OPFS directory in a worker, a map in tests. */
export interface Store {
  get(name: string): Promise<Uint8Array<ArrayBuffer> | null>;
  put(name: string, bytes: Uint8Array): Promise<void>;
  list(): Promise<string[]>;
  remove(name: string): Promise<void>;
}

const PREFIX = "lifted-";
const SUFFIX = ".wasm";

const hex = (b: ArrayBuffer) => [...new Uint8Array(b)].map((x) => x.toString(16).padStart(2, "0")).join("");

/**
 * The entry name for this disc's XBE and this lifter. `lifterSha256`, the
 * lifter's hash from the deploy's manifest (siteBlobs.ts), stands in for
 * hashing its bytes again; the name is the same either way.
 */
export async function entryName(xbe: Uint8Array<ArrayBuffer>, lifter: ArrayBuffer, lifterSha256?: string): Promise<string> {
  const known = lifterSha256 && /^[0-9a-f]{64}$/.test(lifterSha256) ? lifterSha256 : null;
  const [a, b] = await Promise.all([crypto.subtle.digest("SHA-256", xbe), known ?? crypto.subtle.digest("SHA-256", lifter).then(hex)]);
  return `${PREFIX}${hex(a)}-${b}${SUFFIX}`;
}

/** Whether `name` is one of this cache's entries, or a temporary of one. */
export const isEntry = (name: string) => name.startsWith(PREFIX);

/**
 * The module for `name`: the stored one, else `lift()`'s, which is then
 * stored in place of every other entry. `hit` says which. A valid module
 * starts with wasm's magic; anything else in the store is lifted again.
 */
export async function cachedLift(
  store: Store | null,
  name: string,
  lift: () => Uint8Array<ArrayBuffer>,
): Promise<{ bytes: Uint8Array<ArrayBuffer>; hit: boolean }> {
  if (store) {
    const kept = await store.get(name).catch(() => null);
    if (kept && kept.length >= 8 && kept[0] === 0 && kept[1] === 0x61 && kept[2] === 0x73 && kept[3] === 0x6d) {
      return { bytes: kept, hit: true };
    }
  }
  const bytes = lift();
  if (store) {
    try {
      for (const old of await store.list()) if (isEntry(old) && old !== name) await store.remove(old);
      await store.put(name, bytes);
    } catch {
      // Quota or a private window: the next visit lifts again.
    }
  }
  return { bytes, hit: false };
}

/** The origin private file system's root, where the browser has one. */
export async function opfsStore(): Promise<Store | null> {
  const storage = (globalThis.navigator as Navigator | undefined)?.storage;
  if (!storage || typeof storage.getDirectory !== "function") return null;
  let dir: FileSystemDirectoryHandle;
  try {
    dir = await storage.getDirectory();
  } catch {
    return null;
  }
  return {
    async get(name) {
      try {
        const f = await (await dir.getFileHandle(name)).getFile();
        return new Uint8Array(await f.arrayBuffer());
      } catch {
        return null;
      }
    },
    async put(name, bytes) {
      // Written under a temporary name and moved, so a visit that ends
      // mid-write leaves no entry rather than half of one.
      const tmp = `${name}.tmp`;
      const h = await dir.getFileHandle(tmp, { create: true });
      const w = await h.createWritable();
      await w.write(bytes as Uint8Array<ArrayBuffer>);
      await w.close();
      const movable = h as FileSystemFileHandle & { move?: (name: string) => Promise<void> };
      if (typeof movable.move === "function") {
        await movable.move(name);
      } else {
        // No move: write the entry itself and drop the temporary.
        const e = await (await dir.getFileHandle(name, { create: true })).createWritable();
        await e.write(bytes as Uint8Array<ArrayBuffer>);
        await e.close();
        await dir.removeEntry(tmp);
      }
    },
    async list() {
      const names: string[] = [];
      for await (const k of (dir as FileSystemDirectoryHandle & { keys(): AsyncIterable<string> }).keys()) names.push(k);
      return names;
    },
    async remove(name) {
      await dir.removeEntry(name);
    },
  };
}
