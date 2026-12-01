import { afterEach, expect, test } from "bun:test";
import { keeper, keeps, savesName, SETTINGS, type Timers } from "../../src/halo2/gameKeep";
import { opfsStore, type Store } from "../../src/halo2/liftCache";

/** A store in a map, with every write counted. */
function memory() {
  const files = new Map<string, Uint8Array<ArrayBuffer>>();
  let writes = 0;
  const store: Store = {
    get: async (n) => files.get(n) ?? null,
    put: async (n, b) => { writes++; files.set(n, new Uint8Array(b)); },
    list: async () => [...files.keys()],
    remove: async (n) => void files.delete(n),
  };
  return { files, store, writes: () => writes };
}

/** Timers the test runs by hand. */
function manual() {
  const due = new Map<number, () => void>();
  let id = 0;
  const timers: Timers = {
    set: (f) => { due.set(++id, f); return id; },
    clear: (t) => void due.delete(t as number),
  };
  const run = async () => {
    const fs = [...due.values()];
    due.clear();
    for (const f of fs) f();
    await new Promise((r) => setTimeout(r, 0));
  };
  return { timers, run, pending: () => due.size };
}

const bytes = (s: string) => new TextEncoder().encode(s);
const text = (b: Uint8Array | null | undefined) => (b ? new TextDecoder().decode(b) : null);

test("changes are written once per delay, the newest copy", async () => {
  const { files, store, writes } = memory();
  const clock = manual();
  const k = keeper(store, "saves", 2000, clock.timers);
  k.offer(bytes("one"));
  k.offer(bytes("two"));
  k.offer(bytes("three"));
  expect(clock.pending()).toBe(1);
  expect(writes()).toBe(0);
  await clock.run();
  expect(writes()).toBe(1);
  expect(text(files.get("saves"))).toBe("three");
  // Nothing new: nothing waits and nothing is written.
  await clock.run();
  expect(writes()).toBe(1);
});

test("a flush writes what waits at once, and only once", async () => {
  const { files, store, writes } = memory();
  const clock = manual();
  const k = keeper(store, "settings", 2000, clock.timers);
  k.offer(bytes("[graphics]\nfps = 60\n"));
  await k.flush();
  expect(text(files.get("settings"))).toBe("[graphics]\nfps = 60\n");
  expect(clock.pending()).toBe(0);
  await k.flush();
  await clock.run();
  expect(writes()).toBe(1);
});

test("the next visit loads what the last one kept; a failed write costs only that copy", async () => {
  const { store } = memory();
  const first = keeper(store, "saves", 10);
  expect(await first.load()).toBeNull();
  first.offer(bytes("disk"));
  await first.flush();
  expect(text(await keeper(store, "saves", 10).load())).toBe("disk");

  let fail = true;
  const flaky: Store = { ...store, put: async (n, b) => { if (fail) throw new Error("quota"); await store.put(n, b); } };
  const k = keeper(flaky, "saves", 10);
  k.offer(bytes("lost"));
  await k.flush();
  fail = false;
  k.offer(bytes("kept"));
  await k.flush();
  expect(text(await k.load())).toBe("kept");
});

test("no store keeps nothing and loads nothing", async () => {
  const k = keeper(null, "saves", 10);
  k.offer(bytes("x"));
  await k.flush();
  expect(await k.load()).toBeNull();
});

test("saves are kept per disc, the settings once for every disc", async () => {
  const { files, store } = memory();
  const a = await keeps(store, bytes("xbe one"));
  const b = await keeps(store, bytes("xbe two"));
  a.saves.offer(bytes("saves one"));
  b.saves.offer(bytes("saves two"));
  a.settings.offer(bytes("settings"));
  await Promise.all([a.flush(), b.flush()]);
  const sha = new Bun.CryptoHasher("sha256").update(bytes("xbe one")).digest("hex");
  expect(text(files.get(savesName(sha)))).toBe("saves one");
  expect([...files.keys()].filter((n) => n.startsWith("h2-saves-")).length).toBe(2);
  expect(text(await b.settings.load())).toBe("settings");
  expect(files.has(SETTINGS)).toBe(true);
});

// The origin private file system, stubbed: a directory of files whose
// writables collect what is written.
const realNavigator = globalThis.navigator;
afterEach(() => {
  Object.defineProperty(globalThis, "navigator", { value: realNavigator, configurable: true });
});

function opfs() {
  const files = new Map<string, Uint8Array>();
  const handle = (name: string) => ({
    async getFile() {
      const b = files.get(name);
      if (!b) throw new DOMException("missing", "NotFoundError");
      return new Blob([b as Uint8Array<ArrayBuffer>]);
    },
    async createWritable() {
      const parts: Uint8Array[] = [];
      return {
        async write(b: Uint8Array) { parts.push(new Uint8Array(b)); },
        async close() { files.set(name, new Uint8Array(Buffer.concat(parts))); },
      };
    },
    async move(to: string) { files.set(to, files.get(name)!); files.delete(name); },
  });
  const dir = {
    async getFileHandle(name: string, o?: { create?: boolean }) {
      if (!files.has(name) && !o?.create) throw new DOMException("missing", "NotFoundError");
      if (!files.has(name)) files.set(name, new Uint8Array());
      return handle(name);
    },
    async removeEntry(name: string) { files.delete(name); },
    async *keys() { yield* files.keys(); },
  };
  Object.defineProperty(globalThis, "navigator", {
    value: { storage: { getDirectory: async () => dir } },
    configurable: true,
  });
  return files;
}

test("the settings and saves round-trip through the origin private file system", async () => {
  const files = opfs();
  const store = await opfsStore();
  expect(store).not.toBeNull();
  const visit = await keeps(store, bytes("xbe"));
  visit.settings.offer(bytes("[hud]\nposition = 1\n"));
  visit.saves.offer(bytes("H2RS…"));
  await visit.flush();
  expect([...files.keys()].some((n) => n.endsWith(".tmp"))).toBe(false);

  const next = await keeps(await opfsStore(), bytes("xbe"));
  expect(text(await next.settings.load())).toBe("[hud]\nposition = 1\n");
  expect(text(await next.saves.load())).toBe("H2RS…");
  expect(await (await keeps(await opfsStore(), bytes("another disc"))).saves.load()).toBeNull();
});
