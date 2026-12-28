import { expect, test } from "bun:test";
import { FORGE_FILES, forgeRows, loadForge, merged, saveForge, withImport } from "../../src/halo2/forgeKeep";
import { ForgeMaker, type ForgeWorker } from "../../src/halo2/forgeMaker";
import type { Store } from "../../src/halo2/liftCache";

const variant = (title: string, map = "lockout") => JSON.stringify({ title, base: { map, sha256: "00" } });
const castle = "map-variants/lockout/castle.h2mapvariant";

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

test("a save keeps what another tab saved meanwhile", async () => {
  const { store } = memory();
  await saveForge(store, {}, { [castle]: "1" });
  await saveForge(store, {}, { "forge/prefabs/tower.h2prefab": "2" });
  expect(await loadForge(store)).toEqual({ [castle]: "1", "forge/prefabs/tower.h2prefab": "2" });
  await saveForge(store, { [castle]: "1" }, {});
  expect(await loadForge(store)).toEqual({ "forge/prefabs/tower.h2prefab": "2" });
  expect(merged({ a: "theirs" }, { a: "old" }, { a: "mine" })).toEqual({ a: "mine" });
});

test("kept files that do not read are an error, not none", async () => {
  const { files, store } = memory();
  expect(await loadForge(store)).toEqual({});
  files.set(FORGE_FILES, new TextEncoder().encode("[1]"));
  expect(loadForge(store)).rejects.toThrow("do not read");
});

test("a picked file goes where the game looks for it", () => {
  const first = withImport({}, "My Castle.h2mapvariant", variant("My Castle!"));
  if ("why" in first) throw new Error(first.why);
  expect(first.row).toMatchObject({ path: "map-variants/lockout/my_castle.h2mapvariant", title: "My Castle!", map: "lockout", kind: "variant" });
  // The same name on the same map takes the old one's place; a name the letters of which clash has its own file.
  const again = withImport(first.files, "x.h2mapvariant", variant("my castle!"));
  const other = withImport(first.files, "x.h2mapvariant", variant("My Castle?"));
  if ("why" in again || "why" in other) throw new Error("refused");
  expect(Object.keys(again.files)).toEqual([first.row.path]);
  expect(other.row.path).toBe("map-variants/lockout/my_castle-2.h2mapvariant");
  const prefab = withImport({}, "Tower.h2prefab", JSON.stringify({ name: "tower" }));
  if ("why" in prefab) throw new Error(prefab.why);
  expect(prefab.row.path).toBe("forge/prefabs/tower.h2prefab");
});

test("a file that is not Forge's is refused with the reason", () => {
  for (const [name, text] of [["a.map", "{}"], ["a.h2mapvariant", "nope"], ["a.h2mapvariant", variant("x", "../y")], ["a.h2prefab", JSON.stringify({ name: "../x" })]] as const) {
    expect("why" in withImport({}, name, text)).toBe(true);
  }
});

test("the maps come before the prefabs, and one that does not read has its file's name", () => {
  const rows = forgeRows({ "forge/prefabs/tower.h2prefab": JSON.stringify({ name: "tower" }), [castle]: "cut sho", "map-variants/lockout/a.h2mapvariant": variant("Arena") });
  expect(rows.map((r) => r.title)).toEqual(["Arena", "castle.h2mapvariant", "tower"]);
});

test("asks are done in turn over the disc's maps, and the worker ends with the last", async () => {
  const asked: unknown[] = [];
  let started = 0, stopped = 0;
  const worker = (): ForgeWorker => {
    started++;
    return {
      ask: async (q, heard) => {
        if (q.op === "isoList") return { handle: 1, report: { maps: [{ path: "maps/Lockout.map" }] } } as never;
        asked.push(q.files.map((f) => [f.name, f.inside]));
        const ask = JSON.parse(q.ask);
        if (ask.kind === "hash") return { answer: { kind: "hash", map: ask.map, hash: "ab" }, file: null } as never;
        heard?.({ doing: "Adding the pieces", done: 1, of: 3 });
        if (ask.kind === "kits") {
          if (ask.maps[0] === "bad") throw new Error("out of memory");
          return { answer: { kind: "kits", kits: [{ map: "lockout", stamp: "s", files: [] }], failures: [] }, file: new Blob(["kit"]) } as never;
        }
        if (ask.document === "bad") throw new Error("out of memory");
        return { answer: { kind: "built", id: ask.id, files: [] }, file: new Blob(["map"]) } as never;
      },
      stop: () => void stopped++,
    };
  };
  const maker = new ForgeMaker(new File(["disc"], "h2.iso"), worker);
  maker.ask(JSON.stringify({ kind: "hash", map: "lockout" }));
  maker.ask(JSON.stringify({ kind: "build", id: "1", document: "{}" }));
  maker.ask(JSON.stringify({ kind: "build", id: "2", document: "bad" }));
  await maker.idle();
  const got = maker.take();
  expect(got.map((a) => JSON.parse(a.text).kind)).toEqual(["hash", "says", "built", "says", "failed"]);
  expect(JSON.parse(got[1]!.text).doing).toBe("Adding the pieces (2 of 3)");
  expect(await got[2]!.file!.text()).toBe("map");
  expect(JSON.parse(got[4]!.text).sentence).toContain("out of memory");
  expect(asked[0]).toEqual([["lockout.map", "maps/Lockout.map"]]);
  expect(started).toBe(1);
  maker.ask(JSON.stringify({ kind: "kits", maps: ["lockout"] }));
  maker.ask(JSON.stringify({ kind: "kits", maps: ["bad"] }));
  await maker.idle();
  const kits = maker.take();
  expect(kits.map((a) => JSON.parse(a.text).kind)).toEqual(["kits", "kits"]);
  expect(await kits[0]!.file!.text()).toBe("kit");
  expect(JSON.parse(kits[1]!.text)).toMatchObject({ kits: [], failures: ["The maps could not be made: out of memory"] });
  expect(stopped).toBeGreaterThan(0);
  expect(maker.take()).toEqual([]);
});
