import { expect, test } from "bun:test";
import { loadForge, saveForge } from "../../src/halo2/forgeKeep";
import type { Store } from "../../src/halo2/liftCache";
import { ForgeFilesOf, sharedName } from "../../src/halo2/studio/forgeFiles";

const castle = "map-variants/lockout/castle.h2mapvariant";
const tower = "forge/prefabs/tower.h2prefab";

function memory(): Store {
  const files = new Map<string, Uint8Array<ArrayBuffer>>();
  return {
    get: async (name) => files.get(name) ?? null,
    put: async (name, bytes) => void files.set(name, new Uint8Array(bytes)),
    list: async () => [...files.keys()],
    remove: async (name) => void files.delete(name),
  };
}

function studio(store: Store | null) {
  const told: [string, string | null][] = [];
  return { told, files: new ForgeFilesOf(async () => store, (path, text) => told.push([path, text])) };
}

test("only Forge maps and prefabs are shared", () => {
  expect(sharedName(`/data/${castle}`)).toBe(castle);
  expect(sharedName(`/data/${tower}`)).toBe(tower);
  for (const path of ["/data/packages/mine/map-variants/lockout/castle.h2mapvariant", "/data/map-variants/notes.txt", `/maps/${castle}`]) expect(sharedName(path)).toBeNull();
});

test("Studio hears what a game saved, and not what it wrote itself", async () => {
  const store = memory();
  await saveForge(store, {}, { [castle]: "1" });
  const { told, files } = studio(store);
  await files.look();
  expect(told.splice(0)).toEqual([[`/data/${castle}`, "1"]]);
  await files.keep(tower, "mine");
  await files.look();
  expect(told).toEqual([]);
  await saveForge(store, { [castle]: "1" }, { [castle]: "2" });
  await saveForge(store, { [tower]: "mine" }, {});
  await files.look();
  expect(told).toEqual([[`/data/${castle}`, "2"], [`/data/${tower}`, null]]);
});

test("a save keeps what a game saved meanwhile", async () => {
  const store = memory();
  const { told, files } = studio(store);
  await files.look();
  await saveForge(store, {}, { [castle]: "game" });
  await files.keep(tower, "mine");
  expect(await loadForge(store)).toEqual({ [castle]: "game", [tower]: "mine" });
  expect(told).toEqual([[`/data/${castle}`, "game"]]);
  await files.keep(tower, null);
  expect(await loadForge(store)).toEqual({ [castle]: "game" });
});

test("what cannot be kept is said, and the next is tried again", async () => {
  await expect(studio(null).files.keep(castle, "1")).rejects.toThrow("Export the Forge map");
  const store = memory();
  await store.put("h2-forge-files.json", new TextEncoder().encode("{"));
  const { files } = studio(store);
  await expect(files.keep(castle, "1")).rejects.toThrow();
  await store.remove("h2-forge-files.json");
  await files.keep(castle, "1");
  expect(await loadForge(store)).toEqual({ [castle]: "1" });
});
