import { expect, test } from "bun:test";
import { cachedLift, entryName, isEntry, type Store } from "../../src/halo2/liftCache";
import { liftCacheWanted } from "../../src/halo2/liftedRun";

/** A store in a map, with every call counted. */
function memory() {
  const files = new Map<string, Uint8Array<ArrayBuffer>>();
  const store: Store = {
    get: async (n) => files.get(n) ?? null,
    put: async (n, b) => void files.set(n, new Uint8Array(b)),
    list: async () => [...files.keys()],
    remove: async (n) => void files.delete(n),
  };
  return { files, store };
}

const wasm = (tag: number) => new Uint8Array([0, 0x61, 0x73, 0x6d, 1, 0, 0, 0, tag]);
const bytes = (s: string) => new TextEncoder().encode(s);

test("the entry is named by both the XBE and the lifter", async () => {
  const a = await entryName(bytes("xbe one"), bytes("lifter one").buffer);
  expect(isEntry(a)).toBe(true);
  expect(a).toMatch(/^lifted-[0-9a-f]{64}-[0-9a-f]{64}\.wasm$/);
  expect(await entryName(bytes("xbe one"), bytes("lifter one").buffer)).toBe(a);
  expect(await entryName(bytes("xbe two"), bytes("lifter one").buffer)).not.toBe(a);
  expect(await entryName(bytes("xbe one"), bytes("lifter two").buffer)).not.toBe(a);
});

test("the manifest's lifter hash names the same entry as hashing the lifter", async () => {
  const lifter = bytes("lifter one");
  const sha = new Bun.CryptoHasher("sha256").update(lifter).digest("hex");
  const hashed = await entryName(bytes("xbe one"), lifter.buffer);
  expect(await entryName(bytes("xbe one"), lifter.buffer, sha)).toBe(hashed);
  // Not a hash: the bytes are hashed instead.
  expect(await entryName(bytes("xbe one"), lifter.buffer, "nope")).toBe(hashed);
});

test("a second visit takes the kept module and lifts nothing", async () => {
  const { files, store } = memory();
  let lifts = 0;
  const lift = () => (lifts++, wasm(1));
  const first = await cachedLift(store, "lifted-a-b.wasm", lift);
  expect(first.hit).toBe(false);
  expect([...files.keys()]).toEqual(["lifted-a-b.wasm"]);
  const second = await cachedLift(store, "lifted-a-b.wasm", lift);
  expect(second.hit).toBe(true);
  expect(second.bytes).toEqual(first.bytes);
  expect(lifts).toBe(1);
});

test("a new entry replaces the old ones and leaves other files alone", async () => {
  const { files, store } = memory();
  files.set("lifted-old.wasm", wasm(1));
  files.set("lifted-old.wasm.tmp", wasm(1));
  files.set("saves.bin", new Uint8Array([7]));
  await cachedLift(store, "lifted-new.wasm", () => wasm(2));
  expect([...files.keys()].sort()).toEqual(["lifted-new.wasm", "saves.bin"]);
});

test("a damaged entry is lifted again, and a failing store only costs the cache", async () => {
  const { files, store } = memory();
  files.set("lifted-x.wasm", new Uint8Array([1, 2, 3]));
  const r = await cachedLift(store, "lifted-x.wasm", () => wasm(3));
  expect(r.hit).toBe(false);
  expect(files.get("lifted-x.wasm")).toEqual(wasm(3));
  const broken: Store = {
    get: async () => {
      throw new Error("no storage");
    },
    put: async () => {
      throw new Error("quota");
    },
    list: async () => [],
    remove: async () => {},
  };
  expect((await cachedLift(broken, "lifted-y.wasm", () => wasm(4))).bytes).toEqual(wasm(4));
  expect((await cachedLift(null, "lifted-y.wasm", () => wasm(5))).hit).toBe(false);
});

test("?nocache turns the cache off", () => {
  expect(liftCacheWanted("")).toBe(true);
  expect(liftCacheWanted("?boot=lifted")).toBe(true);
  expect(liftCacheWanted("?boot=lifted&nocache")).toBe(false);
});
