import { expect, test } from "bun:test";
import { FORGE_FILES, forgeRows, loadForge, merged, saveForge, withImport } from "../../src/halo2/forgeKeep";
import { BuiltFiles, ForgeMaker, type ForgeWorker } from "../../src/halo2/forgeMaker";
import { FOLDER_HANDLES } from "../../src/halo2/extraDiscs";
import { FORGE_FILES_HELD, PLAY_MAP } from "../../src/halo2/studioPlay";
import type { DiscFile } from "../../src/halo2/protocol";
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
        if (ask.kind === "job") {
          if (ask.work.make === "nav") throw new Error("out of memory");
          return { answer: { kind: "made", job: ask.job, made: { made: ask.work.make } }, file: ask.work.make === "copy" ? new Blob(["copy"]) : null } as never;
        }
        if (ask.document === "bad") throw new Error("out of memory");
        return { answer: { kind: "built", id: ask.id, files: [] }, file: new Blob(["map"]) } as never;
      },
      stop: () => void stopped++,
    };
  };
  const maker = new ForgeMaker(new File(["disc"], "h2.iso"), undefined, worker);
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
  // A session's builds go by their number.
  for (const [job, make] of ["donors", "copy", "nav"].entries()) maker.ask(JSON.stringify({ kind: "job", job, work: { make } }));
  await maker.idle();
  const jobs = maker.take();
  expect(jobs.map((a) => JSON.parse(a.text))).toMatchObject([
    { kind: "doing", job: 0, doing: "Adding the pieces (2 of 3)" }, { kind: "made", job: 0, made: { made: "donors" } },
    { kind: "doing", job: 1 }, { kind: "made", job: 1 },
    { kind: "doing", job: 2 }, { kind: "notMade", job: 2, sentence: "It could not be built: out of memory" },
  ]);
  expect(await jobs[3]!.file!.text()).toBe("copy");
  expect(jobs[1]!.file).toBeNull();
  expect(stopped).toBeGreaterThan(0);
  expect(maker.take()).toEqual([]);
});

test("the Map Pack's maps are read from its own disc, and a bad one leaves Halo 2's", async () => {
  const disc = new File(["disc"], "h2.iso"), pack = new File(["pack"], "pack.iso");
  const lists = new Map([
    [disc, ["maps/lockout.map", "maps/shared.map"]],
    [pack, ["/demos/dlc/4D530064/Turf.map", "/demos/dlc/4D530064/shared.map", "/demos/other/cut.map"]],
  ]);
  let files: DiscFile[] = [];
  const log: string[] = [];
  const worker = (): ForgeWorker => ({
    ask: async (q) => {
      if (q.op === "isoList") {
        const paths = lists.get(q.file);
        if (!paths) throw new Error("not a disc");
        return { report: { maps: paths.map((path) => ({ path })) } } as never;
      }
      files = q.files;
      return { answer: { kind: "hash", map: "turf", hash: "ab" }, file: null } as never;
    },
    stop: () => {},
  });
  for (const given of [pack, new File(["?"], "x.iso")]) {
    const maker = new ForgeMaker(disc, given, worker, (line) => log.push(line));
    maker.ask(JSON.stringify({ kind: "hash", map: "turf" }));
    await maker.idle();
    expect(files.map((f) => [f.name, f.file === pack])).toEqual([["lockout.map", false], ["shared.map", false], ...(given === pack ? [["turf.map", true]] : [])]);
  }
  expect(log).toEqual(["Forge: the Map Pack was not read: not a disc"]);
});

test("a built map has its handle until the game has finished with it", () => {
  const read = new Set<number>();
  const files = new BuiltFiles((handle) => read.has(handle));
  const [first, second] = [new Blob(["1"]), new Blob(["2"])];
  const handle = files.hold(first);
  expect(handle).toBeGreaterThan(PLAY_MAP);
  read.add(handle);
  files.tidy();
  const next = files.hold(second);
  expect(next).not.toBe(handle);
  expect([files.get(handle), files.get(next)]).toEqual([first, second]);
  files.tidy();
  expect(files.get(next)).toBeUndefined();
  read.clear();
  files.tidy();
  expect(files.get(handle)).toBeUndefined();
  read.add(files.hold(first));
  for (let n = 1; n < FORGE_FILES_HELD; n++) expect(files.hold(second)).toBeLessThan(FOLDER_HANDLES);
  expect(() => files.hold(second)).toThrow("still reading");
});
